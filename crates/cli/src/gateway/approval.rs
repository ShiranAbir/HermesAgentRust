//! Gateway approval transport for streamed chat turns.
//!
//! Upstream registers a streaming completion as a run keyed by its completion ID
//! (`api_server_openai_routes.py::_register_stream_approval`), emits an
//! `approval.request` SSE event when a tool call needs a human, and takes the
//! answer at `POST /v1/runs/{run_id}/approval` (`api_server_runs.py::
//! _handle_run_approval`). The run lifecycle routes live in `runs.rs`.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use hermes_contracts::SessionId;
use hermes_runtime::approval::{
    ApprovalPrompt, ApprovalRequest, ApprovalScope, PromptChoice, SessionApprovals,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, oneshot};

use super::{GatewayState, auth_error, authorized};

/// Finished runs kept so a late answer reports `approval_not_active`, not a missing run.
const RETAINED_RUNS: usize = 256;
const MAX_REQUEST_ID_CHARS: usize = 256;

struct Pending {
    request_id: String,
    answer: oneshot::Sender<PromptChoice>,
}

struct Run {
    owner: Arc<str>,
    active: bool,
    pending: Option<Pending>,
}

#[derive(Default)]
struct Runs {
    runs: HashMap<String, Run>,
    order: VecDeque<String>,
}

pub enum Resolution {
    NotFound,
    NotActive,
    NotPending,
    Resolved,
}

/// Streamed turns awaiting approval, each owned by the auth scope that started it.
#[derive(Default)]
pub struct ApprovalRegistry {
    runs: Mutex<Runs>,
    counter: AtomicU64,
}

impl ApprovalRegistry {
    fn lock(&self) -> std::sync::MutexGuard<'_, Runs> {
        self.runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn register(&self, run_id: &str, owner: &Arc<str>) {
        let mut runs = self.lock();
        runs.order.push_back(run_id.to_owned());
        runs.runs.insert(
            run_id.to_owned(),
            Run {
                owner: Arc::clone(owner),
                active: true,
                pending: None,
            },
        );
        while runs.order.len() > RETAINED_RUNS {
            let Some(oldest) = runs.order.front().cloned() else {
                break;
            };
            if runs.runs.get(&oldest).is_some_and(|run| run.active) {
                break;
            }
            runs.order.pop_front();
            runs.runs.remove(&oldest);
        }
    }

    /// The turn ended: its approvals are no longer answerable.
    pub fn finish(&self, run_id: &str) {
        if let Some(run) = self.lock().runs.get_mut(run_id) {
            run.active = false;
            run.pending = None;
        }
    }

    fn owns(&self, run_id: &str, owner: &str) -> bool {
        self.lock()
            .runs
            .get(run_id)
            .is_some_and(|run| run.owner.as_ref() == owner)
    }

    fn begin(&self, run_id: &str) -> Option<(String, oneshot::Receiver<PromptChoice>)> {
        let mut runs = self.lock();
        let run = runs.runs.get_mut(run_id).filter(|run| run.active)?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let count = self.counter.fetch_add(1, Ordering::Relaxed);
        let digest = Sha256::digest(format!("{run_id}:{nanos}:{count}"));
        let request_id: String = digest
            .iter()
            .take(16)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let (answer, receiver) = oneshot::channel();
        run.pending = Some(Pending {
            request_id: request_id.clone(),
            answer,
        });
        Some((request_id, receiver))
    }

    fn withdraw(&self, run_id: &str, request_id: &str) {
        if let Some(run) = self.lock().runs.get_mut(run_id)
            && run
                .pending
                .as_ref()
                .is_some_and(|pending| pending.request_id == request_id)
        {
            run.pending = None;
        }
    }

    fn resolve(
        &self,
        run_id: &str,
        owner: &str,
        request_id: Option<&str>,
        choice: PromptChoice,
    ) -> Resolution {
        let mut runs = self.lock();
        let Some(run) = runs
            .runs
            .get_mut(run_id)
            .filter(|run| run.owner.as_ref() == owner)
        else {
            return Resolution::NotFound;
        };
        if !run.active {
            return Resolution::NotActive;
        }
        let matches = run.pending.as_ref().is_some_and(|pending| {
            request_id.is_none_or(|requested| requested == pending.request_id)
        });
        if !matches {
            return Resolution::NotPending;
        }
        match run
            .pending
            .take()
            .map(|pending| pending.answer.send(choice))
        {
            Some(Ok(())) => Resolution::Resolved,
            _ => Resolution::NotPending,
        }
    }
}

/// Releases a run's approvals when its stream ends or the client disconnects.
pub struct RunGuard {
    pub registry: Arc<ApprovalRegistry>,
    pub run_id: String,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.registry.finish(&self.run_id);
    }
}

/// Asks the streaming client through an `approval.request` SSE event.
pub struct SsePrompt {
    pub registry: Arc<ApprovalRegistry>,
    pub run_id: String,
    pub session_id: String,
    pub timeout_seconds: u64,
    pub events: mpsc::UnboundedSender<Value>,
}

struct Withdraw<'a> {
    registry: &'a ApprovalRegistry,
    run_id: &'a str,
    request_id: &'a str,
}

impl Drop for Withdraw<'_> {
    fn drop(&mut self) {
        self.registry.withdraw(self.run_id, self.request_id);
    }
}

/// Upstream `_approval_event_choices`.
fn event_choices(allow_session: bool, allow_permanent: bool) -> Vec<&'static str> {
    if !allow_session {
        vec!["once", "deny"]
    } else if allow_permanent {
        vec!["once", "session", "always", "deny"]
    } else {
        vec!["once", "session", "deny"]
    }
}

#[async_trait]
impl ApprovalPrompt for SsePrompt {
    async fn ask(&self, _session: &SessionId, request: &ApprovalRequest<'_>) -> PromptChoice {
        let Some((request_id, answer)) = self.registry.begin(&self.run_id) else {
            return PromptChoice::Unavailable;
        };
        let _withdraw = Withdraw {
            registry: &self.registry,
            run_id: &self.run_id,
            request_id: &request_id,
        };
        let (allow_session, allow_permanent, rule) = match request.scope {
            ApprovalScope::Once => (false, false, ""),
            ApprovalScope::Session(rule) => (true, false, rule),
            ApprovalScope::Permanent(rule) => (true, true, rule),
        };
        let pattern_key = if rule.is_empty() {
            request.tool_name.to_owned()
        } else {
            format!("{}:{rule}", request.tool_name)
        };
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        let event = json!({
            "command": request.description,
            "pattern_key": pattern_key,
            "pattern_keys": [pattern_key],
            "description": request.description,
            "allow_permanent": allow_permanent,
            "allow_session": allow_session,
            "request_id": request_id,
            "timeout_s": self.timeout_seconds,
            "event": "approval.request",
            "run_id": self.run_id,
            "timestamp": timestamp,
            "session_id": self.session_id,
            "choices": event_choices(allow_session, allow_permanent),
        });
        if self.events.send(event).is_err() {
            return PromptChoice::Unavailable;
        }
        answer.await.unwrap_or(PromptChoice::Unavailable)
    }
}

/// Everything a streamed turn needs to prompt and keep its grants.
pub struct StreamApprovals {
    pub approvals: SessionApprovals<'static>,
    pub prompt: SsePrompt,
}

/// Upstream `canonical_approval_choice` plus the four answers the route accepts.
fn parse_choice(raw: Option<&Value>) -> Option<(&'static str, PromptChoice)> {
    let text = raw.and_then(Value::as_str)?.trim().to_lowercase();
    match text.as_str() {
        "once" | "approve" | "approved" | "allow" => Some(("once", PromptChoice::Once)),
        "session" => Some(("session", PromptChoice::Session)),
        "always" => Some(("always", PromptChoice::Always)),
        "deny" => Some(("deny", PromptChoice::Deny)),
        _ => None,
    }
}

pub(super) fn openai_error(status: StatusCode, message: &str, code: Option<&str>) -> Response {
    (
        status,
        Json(json!({"error": {
            "message": message,
            "type": "invalid_request_error",
            "param": null,
            "code": code,
        }})),
    )
        .into_response()
}

/// `POST /v1/runs/{run_id}/approval`.
pub async fn answer(
    State(state): State<GatewayState>,
    Path(run_id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !authorized(&headers, &state.api_key) {
        return auth_error();
    }
    let owner = state.idempotency_scope.as_ref();
    if !state.approvals.owns(&run_id, owner) {
        return openai_error(
            StatusCode::NOT_FOUND,
            &format!("Run not found: {run_id}"),
            Some("run_not_found"),
        );
    }
    let Ok(body) = serde_json::from_slice::<Value>(&body) else {
        return openai_error(StatusCode::BAD_REQUEST, "Invalid JSON", None);
    };
    let request_id = match body.get("request_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(text))
            if !text.trim().is_empty() && text.trim().chars().count() <= MAX_REQUEST_ID_CHARS =>
        {
            Some(text.trim().to_owned())
        }
        Some(_) => {
            return openai_error(
                StatusCode::BAD_REQUEST,
                "Approval request_id is invalid.",
                Some("invalid_approval_request"),
            );
        }
    };
    let Some((choice, prompt_choice)) = parse_choice(body.get("choice")) else {
        return openai_error(
            StatusCode::BAD_REQUEST,
            "Invalid approval choice; expected one of: always, deny, once, session",
            Some("invalid_approval_choice"),
        );
    };
    // `all`/`resolve_all` have nothing more to resolve: one call prompts at a time.
    match state
        .approvals
        .resolve(&run_id, owner, request_id.as_deref(), prompt_choice)
    {
        Resolution::NotFound => openai_error(
            StatusCode::NOT_FOUND,
            &format!("Run not found: {run_id}"),
            Some("run_not_found"),
        ),
        Resolution::NotActive => openai_error(
            StatusCode::CONFLICT,
            &format!("Run has no active approval session: {run_id}"),
            Some("approval_not_active"),
        ),
        Resolution::NotPending => openai_error(
            StatusCode::CONFLICT,
            &format!("Run has no pending approval: {run_id}"),
            Some("approval_not_pending"),
        ),
        Resolution::Resolved => {
            let mut response = json!({
                "object": "hermes.run.approval_response",
                "run_id": run_id,
                "choice": choice,
            });
            if let Some(request_id) = request_id {
                response["request_id"] = Value::String(request_id);
            }
            response["resolved"] = json!(1);
            state.runs.approval_responded(&run_id, &response);
            Json(response).into_response()
        }
    }
}
