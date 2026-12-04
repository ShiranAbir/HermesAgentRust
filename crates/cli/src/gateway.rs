use std::env;
use std::fmt;
use std::future::Future;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ApiMode;
use crate::model::{ChatModel, Completions, Messages, Responses};
use crate::profiles;
use crate::tools::Tools;
use anyhow::{Context, Result, ensure};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use hermes_config::model::ModelConfig;
use hermes_runtime::{TurnInput, TurnLimits, run_turn};
use hermes_sqlite::{SessionNotFound, SqliteSession};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8642;
const VERSION: &str = match option_env!("HERMES_VERSION") {
    Some(version) => version,
    None => "unknown",
};

#[derive(Debug)]
struct RequestedSessionNotFound;

impl fmt::Display for RequestedSessionNotFound {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("requested gateway session was not found")
    }
}

impl std::error::Error for RequestedSessionNotFound {}

#[derive(Clone)]
struct GatewayState {
    api_key: Arc<str>,
    model_name: Arc<str>,
    profile_root: PathBuf,
}

impl GatewayState {
    fn from_environment(profile_name: Option<&str>, profile_root: PathBuf) -> Result<Self> {
        let api_key = env::var("API_SERVER_KEY").unwrap_or_default();
        ensure!(
            has_usable_api_key(&api_key),
            "API_SERVER_KEY is required and must be a non-placeholder secret of at least 16 characters"
        );
        let model_name = resolve_model_name(
            profile_name,
            env::var("API_SERVER_MODEL_NAME").ok().as_deref(),
        );
        Ok(Self {
            api_key: Arc::from(api_key.trim()),
            model_name: Arc::from(model_name),
            profile_root,
        })
    }
}

fn resolve_model_name(profile_name: Option<&str>, explicit: Option<&str>) -> String {
    explicit
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            profile_name
                .filter(|name| !matches!(*name, "default" | "custom"))
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "hermes-agent".to_owned())
}

pub async fn run(profile_name: Option<&str>, profile_root: PathBuf) -> Result<()> {
    let state = GatewayState::from_environment(profile_name, profile_root)?;
    let host = env::var("API_SERVER_HOST")
        .ok()
        .filter(|host| !host.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_HOST.to_owned());
    let port = env::var("API_SERVER_PORT")
        .ok()
        .and_then(|port| port.parse::<u16>().ok())
        .unwrap_or(DEFAULT_PORT);
    let listener = TcpListener::bind((host.as_str(), port))
        .await
        .with_context(|| format!("bind API gateway to {host}:{port}"))?;
    let address = listener.local_addr()?;
    println!("Gateway API listening at http://{address}");
    io::stdout().flush()?;
    serve(listener, state, shutdown_signal()).await
}

pub fn selected_profile_name(profile_root: &Path) -> Option<String> {
    let profiles_dir = profile_root.parent()?;
    if profiles_dir.file_name()?.to_str()? != "profiles" {
        return None;
    }
    profile_root.file_name()?.to_str().map(str::to_owned)
}

async fn serve<F>(listener: TcpListener, state: GatewayState, shutdown: F) -> Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    axum::serve(listener, router(state))
        .with_graceful_shutdown(shutdown)
        .await
        .context("serve API gateway")
}

fn router(state: GatewayState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/health", get(health))
        .route("/v1/models", get(models))
        .route("/v1/chat/completions", post(chat_completions))
        .with_state(state)
}

#[derive(serde::Deserialize)]
struct ChatRequest {
    messages: Vec<ChatMessage>,
    model: Option<String>,
    stream: Option<bool>,
}

#[derive(serde::Deserialize)]
struct ChatMessage {
    role: String,
    content: Option<String>,
}

async fn chat_completions(
    State(state): State<GatewayState>,
    headers: HeaderMap,
    payload: Result<Json<ChatRequest>, axum::extract::rejection::JsonRejection>,
) -> Response {
    if !authorized(&headers, &state.api_key) {
        return auth_error();
    }
    let session_id = match session_id_header(&headers) {
        Ok(session_id) => session_id,
        Err(message) => {
            return api_error(StatusCode::BAD_REQUEST, message, "invalid_request_error");
        }
    };
    let request = match payload {
        Ok(Json(request)) => request,
        Err(_) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "Invalid request body",
                "invalid_request_error",
            );
        }
    };
    if request.stream == Some(true) {
        return api_error(
            StatusCode::BAD_REQUEST,
            "Streaming is not supported by this gateway route",
            "invalid_request_error",
        );
    }
    let [message] = request.messages.as_slice() else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "Exactly one user message is supported",
            "invalid_request_error",
        );
    };
    if message.role != "user" {
        return api_error(
            StatusCode::BAD_REQUEST,
            "A plain-text user message is required",
            "invalid_request_error",
        );
    }
    let Some(content) = message
        .content
        .as_deref()
        .filter(|content| !content.trim().is_empty())
    else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "A plain-text user message is required",
            "invalid_request_error",
        );
    };
    match run_gateway_turn(&state.profile_root, content.to_owned(), session_id).await {
        Ok((session_id, answer)) => {
            let mut response = Json(json!({
            "id": format!("chatcmpl-{session_id}"),
            "object": "chat.completion",
            "created": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),
            "model": request.model.as_deref().map(str::trim).filter(|model| !model.is_empty()).unwrap_or(state.model_name.as_ref()),
            "choices": [{"index": 0, "message": {"role": "assistant", "content": answer}, "finish_reason": "stop"}],
            })).into_response();
            if let Ok(value) = HeaderValue::from_str(&session_id) {
                response.headers_mut().insert("X-Hermes-Session-Id", value);
            }
            response
        }
        Err(error) if error.is::<RequestedSessionNotFound>() => api_error(
            StatusCode::NOT_FOUND,
            "Session was not found",
            "invalid_request_error",
        ),
        Err(_) => api_error(
            StatusCode::BAD_GATEWAY,
            "The configured model request failed",
            "model_error",
        ),
    }
}

fn session_id_header(
    headers: &HeaderMap,
) -> Result<Option<hermes_contracts::SessionId>, &'static str> {
    let Some(value) = headers.get("X-Hermes-Session-Id") else {
        return Ok(None);
    };
    let value = value.to_str().map_err(|_| "Invalid session ID")?.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let bytes = value.as_bytes();
    let drive_prefix = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if value.chars().count() > 256
        || bytes.iter().any(|byte| byte.is_ascii_control())
        || value.contains("..")
        || value.contains(['/', '\\'])
        || drive_prefix
    {
        return Err(if value.chars().count() > 256 {
            "Session ID too long"
        } else {
            "Invalid session ID"
        });
    }
    value
        .to_owned()
        .parse::<hermes_contracts::SessionId>()
        .map(Some)
        .map_err(|_| "Invalid session ID")
}

async fn run_gateway_turn(
    profile_root: &Path,
    content: String,
    requested_session: Option<hermes_contracts::SessionId>,
) -> Result<(String, String)> {
    let config = ModelConfig::parse(&profiles::read_config(profile_root)?)
        .context("read selected profile model settings")?;
    let base_url = config
        .base_url
        .context("model.base_url is required for the gateway")?;
    let model_name = config
        .model
        .context("model.default is required for the gateway")?;
    let tools = Tools::new(false, &[], None, profile_root);
    let definitions = tools.definitions()?;
    let mode = ApiMode::resolve(None, config.api_mode.as_deref(), &base_url)?;
    let is_resume = requested_session.is_some();
    let id = requested_session.unwrap_or_else(hermes_contracts::SessionId::new_interactive);
    let mut session = match SqliteSession::open(profile_root.to_path_buf(), id, is_resume).await {
        Ok(session) => session,
        Err(error) if is_resume && error.as_ref().downcast_ref::<SessionNotFound>().is_some() => {
            return Err(anyhow::Error::new(RequestedSessionNotFound));
        }
        Err(error) => {
            return Err(anyhow::Error::from_boxed(error).context("open gateway session"));
        }
    };
    let mut model = match mode {
        ApiMode::ChatCompletions => {
            ChatModel::Completions(Completions::new(&base_url, model_name, false, definitions)?)
        }
        ApiMode::AnthropicMessages => {
            ChatModel::Messages(Messages::new(&base_url, model_name, false, definitions)?)
        }
        ApiMode::CodexResponses => {
            ChatModel::Responses(Responses::new(&base_url, model_name, false, definitions)?)
        }
    };
    let (sender, mut receiver) = mpsc::channel(16);
    let turn = run_turn(
        &mut session,
        &mut model,
        &tools,
        TurnInput::New(content),
        sender,
        CancellationToken::new(),
        TurnLimits {
            max_model_calls: 1,
            timeout: std::time::Duration::from_secs(60),
        },
    );
    let drain = async { while receiver.recv().await.is_some() {} };
    let (outcome, ()) = tokio::join!(turn, drain);
    let outcome = outcome.context("run gateway model turn")?;
    Ok((outcome.session_id.to_string(), outcome.response))
}

fn api_error(status: StatusCode, message: &str, kind: &str) -> Response {
    (
        status,
        Json(json!({"error": {"message": message, "type": kind}})),
    )
        .into_response()
}

fn auth_error() -> Response {
    (StatusCode::UNAUTHORIZED, Json(json!({"error": {"message": "Invalid gateway API key (API_SERVER_KEY)", "type": "gateway_auth_error", "code": "gateway_auth_failed"}}))).into_response()
}

async fn health() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "platform": "hermes-agent",
        "version": VERSION,
    }))
}

async fn models(State(state): State<GatewayState>, headers: HeaderMap) -> Response {
    if !authorized(&headers, &state.api_key) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "error": {
                    "message": "Invalid gateway API key (API_SERVER_KEY)",
                    "type": "gateway_auth_error",
                    "code": "gateway_auth_failed",
                }
            })),
        )
            .into_response();
    }
    let model_name = state.model_name.as_ref();
    let created = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    Json(json!({
        "object": "list",
        "data": [{
            "id": model_name,
            "object": "model",
            "created": created,
            "owned_by": "hermes",
            "permission": [],
            "root": model_name,
            "parent": null,
        }],
    }))
    .into_response()
}

fn authorized(headers: &HeaderMap, expected: &str) -> bool {
    let Some(header) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let Some(token) = header.strip_prefix("Bearer ") else {
        return false;
    };
    bool::from(token.trim().as_bytes().ct_eq(expected.as_bytes()))
}

fn has_usable_api_key(value: &str) -> bool {
    let key = value.trim();
    if key.chars().count() < 16
        || matches!(
            key.to_ascii_lowercase().as_str(),
            "*" | "**"
                | "***"
                | "changeme"
                | "your_api_key"
                | "your_api_key_here"
                | "your-api-key"
                | "placeholder"
                | "example"
                | "dummy"
                | "null"
                | "none"
        )
    {
        return false;
    }
    let lowered = key.to_ascii_lowercase();
    if lowered.starts_with("your_") && lowered.ends_with("_here") {
        return false;
    }
    for prefix in ["sk-", "ghp_", "hf_"] {
        if let Some(tail) = lowered.strip_prefix(prefix)
            && !tail.is_empty()
            && tail.chars().all(|ch| ch == 'x')
        {
            return false;
        }
    }
    let compact: String = lowered
        .chars()
        .filter(|ch| !matches!(ch, ' ' | '-' | '_'))
        .collect();
    if compact.is_empty() || compact.chars().all(|ch| ch == 'x') {
        return false;
    }
    let authorization = format!("Bearer {key}");
    HeaderValue::from_str(&authorization)
        .ok()
        .and_then(|value| value.to_str().ok().map(str::to_owned))
        .is_some_and(|value| value == authorization)
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::{has_usable_api_key, resolve_model_name};

    #[test]
    fn gateway_key_must_be_present_strong_and_non_placeholder() {
        assert!(has_usable_api_key("synthetic-gateway-key-32-characters"));
        assert!(!has_usable_api_key(""));
        assert!(!has_usable_api_key("too-short"));
        assert!(!has_usable_api_key("placeholder"));
        assert!(!has_usable_api_key("your_api_server_secret_here"));
        assert!(!has_usable_api_key("xxxxxxxxxxxxxxxx"));
        assert!(!has_usable_api_key("sk-xxxxxxxxxxxxxxxx"));
        assert!(!has_usable_api_key("synthetic-gateway-key-é"));
        assert!(!has_usable_api_key("synthetic-gateway-key\nwith-newline"));
    }

    #[test]
    fn advertised_model_uses_override_then_selected_profile_then_default() {
        assert_eq!(
            resolve_model_name(Some("coder"), Some(" operator-model ")),
            "operator-model"
        );
        assert_eq!(resolve_model_name(Some("coder"), None), "coder");
        assert_eq!(resolve_model_name(Some("default"), None), "hermes-agent");
    }
}
