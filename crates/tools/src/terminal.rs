//! The `terminal` tool for foreground commands on the local backend.
//!
//! Ports the schema of upstream `tools/terminal_tool.py`, its foreground argument rules, the
//! result envelope, head/tail truncation with redaction, and the approval flow of
//! `approval/gate.py::check_all_command_guards`. Background processes live in `background`
//! and are managed by the `process` module's `process_manage` tool. PTYs, persistent shell
//! state and non-local backends are recorded as gaps in the parity ledger.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use hermes_config::approval::{ApprovalPolicy, UnattendedMode};
use hermes_config::credentials::ProfileEnv;
use hermes_config::document as doc;
use hermes_exec::{BackendKind, LocalBackend, RawOutcome, TerminalBackend};
use hermes_runtime::ApprovalDecision;
use hermes_runtime::approval::{ApprovalPrompt, ApprovalRequest, ApprovalScope, SessionApprovals};
use serde_json::{Map, Value, json};

use crate::profile_config;
use crate::write_file::{self, ApprovalContext};

mod aliases;
mod allowlist;
pub mod background;
pub mod guard;
pub mod process;

pub const FOREGROUND_MAX_TIMEOUT: u64 = 600;
const DEFAULT_TIMEOUT: u64 = 180;
const TOOL: &str = "terminal";

const DESCRIPTION: &str = "Run shell commands on the OS/shell/backend named in your environment section. The cwd and env persist between calls: activate a virtualenv or export once. Output is truncated, full text saved to a file; never pipe through head/tail just to shorten output.\n\nForeground (default) returns when done; to wait a fixed time, sleep in the foreground, never a background or polling loop. Health-check background servers separately; use process_manage for jobs. Trust the result's \"cwd\" after a cd.";

/// The model-facing definition, exactly upstream's `TERMINAL_SCHEMA`.
pub fn definition() -> Value {
    json!({
        "name": TOOL,
        "description": DESCRIPTION,
        "parameters": {
            "type": "object",
            "properties": {
                "command": {"type": "string"},
                "background": {
                    "type": "boolean",
                    "description": "Only for commands that must keep running after this call returns; returns a session_id.",
                    "default": false
                },
                "timeout": {
                    "type": "integer",
                    "description": format!("Max seconds (default 180, foreground max {FOREGROUND_MAX_TIMEOUT}). Finishing early returns at once, so set it generously. Above {FOREGROUND_MAX_TIMEOUT}s the command runs as a tracked background process with notify_on_complete=true (the result says so; do not re-run it)."),
                    "minimum": 1
                },
                "workdir": {
                    "type": "string",
                    "description": "Absolute working directory for this command only."
                },
                "pty": {
                    "type": "boolean",
                    "description": "With background=true: pseudo-terminal for interactive CLIs (REPLs, coding agents); drive it with process_manage write/submit. Local backend only.",
                    "default": false
                },
                "notify": {
                    "description": "With background=true. true: one notification on exit; use it for anything that ends (builds, tests, deploys), or the job runs silently. ['pattern', ...]: notify when a line matches, only for one-shot readiness on processes that never exit; rate-limited. Omit for servers/daemons.",
                    "anyOf": [
                        {"type": "boolean"},
                        {"type": "array", "items": {"type": "string"}}
                    ]
                },
                "heartbeat": {
                    "type": "integer",
                    "minimum": 0,
                    "default": 0,
                    "description": "With background=true: also notify every N seconds (min 60) with new output; quiet ticks are skipped. For bounded jobs you must react to mid-run, never servers. Implies notify=true; 0 = off."
                },
                "persist_on_release": {
                    "type": "boolean",
                    "default": false,
                    "description": "With background=true: survive session end, /new, compression and other cleanup (not host exit). Only for jobs the user explicitly wants to outlive the conversation."
                }
            },
            "required": ["command"]
        }
    })
}

/// A validated foreground call.
pub struct Request {
    pub command: String,
    pub timeout: u64,
    pub workdir: Option<PathBuf>,
    pub background: Option<Background>,
}

/// How a call starts a tracked background process.
pub struct Background {
    /// The call asked for a notification (`notify`, `heartbeat`, or a promoted timeout).
    pub notify: bool,
    pub patterns: bool,
    pub heartbeat: i64,
    pub pty: bool,
    pub persist: bool,
    /// The over-cap foreground timeout this call was promoted from.
    pub promoted_from: Option<u64>,
}

fn error_json(error: &str, status: Option<&str>) -> String {
    let mut body = json!({"output": "", "exit_code": -1, "error": error});
    if let Some(status) = status {
        body["status"] = json!(status);
    }
    body.to_string()
}

fn tool_error(message: &str) -> String {
    json!({"error": message}).to_string()
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(number) if number.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

fn is_background_shell(command: &str) -> Option<&'static str> {
    let unquoted = strip_quotes(command);
    let padded = format!(" {unquoted} ");
    if ["nohup", "disown", "setsid"].iter().any(|word| {
        padded
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|w| w == *word)
    }) {
        return Some(
            "Foreground command uses shell-level background wrappers (nohup/disown/setsid). Re-send WITHOUT the wrapper as terminal(command=\"<cmd>\", background=true, notify_on_complete=true) so Hermes tracks the process, then run readiness checks and tests in separate commands.",
        );
    }
    let bytes: Vec<char> = unquoted.chars().collect();
    for (index, ch) in bytes.iter().enumerate() {
        if *ch != '&' {
            continue;
        }
        let before = index.checked_sub(1).map(|i| bytes[i]);
        let after = bytes.get(index + 1).copied();
        if before == Some('&')
            || after == Some('&')
            || after == Some('>')
            || before == Some('>')
            || before == Some('<')
            || before == Some('|')
        {
            continue;
        }
        return Some(
            "Foreground command uses '&' backgrounding. Re-send WITHOUT the '&' as terminal(command=\"<cmd>\", background=true) — add notify_on_complete=true for bounded jobs — then run health checks and tests in follow-up terminal calls.",
        );
    }
    None
}

fn strip_quotes(command: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    for ch in command.chars() {
        match quote {
            Some(open) if ch == open => quote = None,
            Some(_) => {}
            None if ch == '\'' || ch == '"' => quote = Some(ch),
            None => out.push(ch),
        }
    }
    out
}

/// Validate a call. `Err` carries the finished tool result for a rejected call.
pub fn request(arguments: &Value, cwd: &Path) -> Result<Request, String> {
    let empty = Map::new();
    let args = arguments.as_object().unwrap_or(&empty);
    if !args.contains_key("command") && args.contains_key("code") {
        return Err(tool_error(
            "terminal received a 'code' parameter, but it requires a shell command in 'command'. Use execute_code(code=...) for Python; for shell, retry as terminal(command=...).",
        ));
    }
    let background = args
        .get("background")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let notify = args.get("notify").filter(|value| !value.is_null());
    let persist = args
        .get("persist_on_release")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let pty = args.get("pty").and_then(Value::as_bool).unwrap_or(false);
    let heartbeat = match args.get("heartbeat") {
        None | Some(Value::Null) => 0,
        Some(Value::Number(number)) if number.as_i64().is_some_and(|value| value >= 0) => {
            number.as_i64().unwrap_or(0)
        }
        Some(_) => {
            return Err(tool_error(
                "heartbeat must be a whole number of seconds (0 disables; positive values are clamped to min 60).",
            ));
        }
    };
    if !background {
        if notify.is_some_and(|value| value != &json!(false)) {
            return Err(tool_error(
                "notify only applies to background commands (foreground results return directly). Either drop it, or run as terminal(command=..., background=true, notify=...).",
            ));
        }
        if pty {
            return Err(tool_error(
                "pty requires background=true (a PTY session is interacted with via process_manage(action='write'/'submit'), which needs a tracked background process). Retry as terminal(command=..., background=true, pty=true).",
            ));
        }
        if persist {
            return Err(tool_error(
                "persist_on_release only applies to background commands (a foreground process is awaited inline and has nothing to persist). Retry as terminal(command=..., background=true, persist_on_release=true).",
            ));
        }
    }
    if let Some(value) = notify
        && !value.is_boolean()
        && !value.is_array()
    {
        return Err(tool_error(
            "notify must be true/false (notify on exit) or a list of strings (notify on output pattern match).",
        ));
    }
    let command = match args.get("command") {
        Some(Value::String(command)) => command.clone(),
        other => {
            let name = other.map_or("NoneType", type_name);
            return Err(error_json(
                &format!("Invalid command: expected string, got {name}"),
                Some("error"),
            ));
        }
    };
    let timeout = match args.get("timeout") {
        None | Some(Value::Null) => None,
        Some(value) => match value.as_i64() {
            Some(seconds) if seconds <= 0 => {
                return Err(tool_error(&format!(
                    "timeout must be a positive number of seconds (got {seconds})."
                )));
            }
            Some(seconds) => Some(seconds.unsigned_abs()),
            None => return Err(tool_error("timeout must be an integer number of seconds.")),
        },
    };
    let mut promoted_from = None;
    if !background {
        if let Some(message) = is_background_shell(&command) {
            return Err(error_json(message, Some("error")));
        }
        if timeout.is_some_and(|seconds| seconds > FOREGROUND_MAX_TIMEOUT) {
            promoted_from = timeout;
        }
    }
    let workdir = match args.get("workdir") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) if !raw.is_empty() => {
            let path = Path::new(raw);
            let resolved = path.canonicalize().ok().filter(|resolved| {
                path.is_absolute() && resolved.starts_with(cwd) && resolved.is_dir()
            });
            match resolved {
                Some(resolved) => Some(resolved),
                None => {
                    return Err(error_json(
                        "workdir must be an absolute path of an existing directory inside the workspace.",
                        Some("error"),
                    ));
                }
            }
        }
        Some(_) => {
            return Err(error_json(
                "workdir must be an absolute path string.",
                Some("error"),
            ));
        }
    };
    let background = if background || promoted_from.is_some() {
        // `notify` is the advertised interface; `notify_on_complete` and `watch_patterns` are
        // upstream's unadvertised aliases, and an explicit `notify` wins.
        let mut notify_on_complete = args
            .get("notify_on_complete")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut patterns = args
            .get("watch_patterns")
            .and_then(Value::as_array)
            .is_some_and(|list| !list.is_empty());
        match notify {
            Some(Value::Bool(flag)) => notify_on_complete = *flag,
            Some(Value::Array(list)) => {
                patterns = !list.is_empty();
                notify_on_complete = false;
            }
            _ => {}
        }
        if heartbeat > 0 {
            notify_on_complete = true;
        }
        if promoted_from.is_some() {
            // Promotion implies notify_on_complete and drops any pattern list.
            notify_on_complete = true;
            patterns = false;
        }
        Some(Background {
            notify: notify_on_complete,
            patterns,
            heartbeat,
            pty,
            persist,
            promoted_from,
        })
    } else {
        None
    };
    Ok(Request {
        command,
        timeout: timeout.unwrap_or(DEFAULT_TIMEOUT),
        workdir,
        background,
    })
}

/// What the approval flow decided for one call, handed from `approve` to `invoke`.
pub enum Verdict {
    Run { note: Option<String> },
    Block(String),
}

pub struct Terminal {
    pub cwd: PathBuf,
    pub profile: PathBuf,
    verdicts: Mutex<HashMap<String, Verdict>>,
    registry: Arc<background::Registry>,
    /// The execution backend selected for this tool (local until other backends are ported).
    backend: Arc<dyn TerminalBackend>,
    /// The interactive `/yolo` toggle: approves without asking, below the hardline floor.
    session_yolo: Arc<AtomicBool>,
}

fn preview(command: &str) -> String {
    let command: String = command.chars().take(200).collect();
    let lines: Vec<String> = command
        .split('\n')
        .map(|line| crate::redact::file_line(line).into_owned())
        .collect();
    lines.join("\n")
}

/// The backend name configured for this profile: `TERMINAL_ENV` from the profile `.env` or the
/// process environment overrides `terminal.backend`, defaulting to `local`.
pub fn configured_backend(profile: &Path) -> String {
    let env = ProfileEnv::load(profile);
    if let Some(name) = env
        .resolve("TERMINAL_ENV", |name| std::env::var(name).ok())
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
    {
        return name;
    }
    profile_config::read_config(profile)
        .ok()
        .and_then(|raw| doc::merged_config(&raw).ok())
        .and_then(|config| {
            doc::get_path(&config, "terminal.backend")
                .ok()
                .flatten()
                .and_then(Value::as_str)
                .map(|name| name.trim().to_ascii_lowercase())
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "local".to_owned())
}

/// The configured execution backend, or the reason it cannot be used in this build.
pub fn backend_for_profile(profile: &Path) -> Result<Arc<dyn TerminalBackend>, String> {
    let name = configured_backend(profile);
    match BackendKind::from_name(&name) {
        Some(BackendKind::Local) => Ok(Arc::new(LocalBackend::new())),
        Some(kind) => Err(format!(
            "The {} terminal backend is not ported in this build. Set terminal.backend: local (or TERMINAL_ENV=local) or wait for the backend port.",
            kind.name()
        )),
        None => Err(format!(
            "Unknown TERMINAL_ENV '{name}'. Use one of: local, docker, ssh, modal, daytona, vercel_sandbox."
        )),
    }
}

/// Whether the terminal tool can run on this profile's configured backend.
pub fn backend_available(profile: &Path) -> bool {
    backend_for_profile(profile).is_ok()
}

impl ApprovalContext {
    fn clause(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::SingleQuery => (
                "single-query mode (-q) runs without a user present to approve it",
                "in single-query mode",
                "single_query_mode",
            ),
            Self::Cron => (
                "cron jobs run without a user present to approve it",
                "in cron jobs",
                "cron_mode",
            ),
            Self::UnattendedPlatform => (
                "this session runs on an unattended platform (api_server) with no user present to approve it",
                "on unattended platforms",
                "unattended_mode",
            ),
        }
    }
}

impl Terminal {
    pub fn new(cwd: PathBuf, profile: PathBuf) -> Self {
        Self {
            cwd,
            profile,
            verdicts: Mutex::default(),
            registry: Arc::default(),
            backend: Arc::new(LocalBackend::new()),
            session_yolo: Arc::default(),
        }
    }

    /// Build the tool with the backend configured for `profile`, or the reason it is
    /// unavailable.
    pub fn open(cwd: PathBuf, profile: PathBuf) -> Result<Self, String> {
        let backend = backend_for_profile(&profile)?;
        Ok(Self {
            cwd,
            profile,
            verdicts: Mutex::default(),
            registry: Arc::default(),
            backend,
            session_yolo: Arc::default(),
        })
    }

    /// Use another execution backend (a sandbox, SSH host, or plugin environment).
    pub fn use_backend(&mut self, backend: Arc<dyn TerminalBackend>) {
        self.backend = backend;
    }

    /// The backend this tool executes commands on.
    pub fn backend(&self) -> &dyn TerminalBackend {
        self.backend.as_ref()
    }

    /// Share the interactive session's `/yolo` flag.
    pub fn use_session_yolo(&mut self, flag: Arc<AtomicBool>) {
        self.session_yolo = flag;
    }

    /// The background processes this tool starts, shared with `process_manage`.
    pub fn registry(&self) -> Arc<background::Registry> {
        Arc::clone(&self.registry)
    }

    /// Start background processes in `registry` instead of this tool's own.
    pub fn use_registry(&mut self, registry: Arc<background::Registry>) {
        self.registry = registry;
    }

    /// The guard of upstream's `check_all_command_guards`, run before the effect starts.
    /// Always records a verdict; the call itself is approved so `invoke` can return the
    /// upstream blocked envelope.
    pub async fn approve(
        &self,
        session: &hermes_contracts::SessionId,
        call: &hermes_contracts::ToolCall,
        context: ApprovalContext,
        prompt: Option<(&SessionApprovals<'_>, &dyn ApprovalPrompt)>,
    ) -> ApprovalDecision {
        let Ok(request) = request(&call.arguments, &self.cwd) else {
            return ApprovalDecision::Approved;
        };
        let verdict = self.judge(session, &request.command, context, prompt).await;
        if let Ok(mut verdicts) = self.verdicts.lock() {
            verdicts.insert(call.id.clone(), verdict);
        }
        ApprovalDecision::Approved
    }

    async fn judge(
        &self,
        session: &hermes_contracts::SessionId,
        command: &str,
        context: ApprovalContext,
        prompt: Option<(&SessionApprovals<'_>, &dyn ApprovalPrompt)>,
    ) -> Verdict {
        if let Some(description) = guard::hardline(command) {
            return Verdict::Block(format!(
                "BLOCKED (hardline): {description}. This command is on the unconditional blocklist and cannot be executed via the agent — not even with --yolo, /yolo, approvals.mode=off, or cron approve mode. If you genuinely need to run it, run it yourself in a terminal outside the agent."
            ));
        }
        if self.session_yolo.load(Ordering::Relaxed)
            || write_file::bypasses_prompt(self.profile.clone()).await
        {
            return Verdict::Run { note: None };
        }
        let entries = match self.grants().await {
            Ok(entries) => entries,
            Err(()) => {
                return Verdict::Block("The profile approval store could not be accessed.".into());
            }
        };
        let findings = guard::dangerous(command);
        let flagged = findings.join("; ");
        // Upstream checks the allowlist before any finding is weighed (`_allowlisted`).
        if let Some(rule) = allowlist::allowlist_entry(command, &entries) {
            return Verdict::Run {
                note: (!findings.is_empty()).then(|| {
                    format!(
                        "Command was flagged ({flagged}) and auto-approved by the command_allowlist entry `{rule}` in config.yaml."
                    )
                }),
            };
        }
        if findings.is_empty() {
            return Verdict::Run { note: None };
        }
        let pending: Vec<&String> = findings
            .iter()
            .filter(|key| !guard::key_approved(key, &entries))
            .collect();
        if pending.is_empty() {
            return Verdict::Run {
                note: Some(format!(
                    "Command was flagged ({flagged}) and auto-approved by the command_allowlist entry or 'always' approval the user saved earlier."
                )),
            };
        }
        let description = pending
            .iter()
            .map(|key| key.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        if let Some((approvals, prompt)) = prompt {
            let shown = format!(
                "Run command flagged as dangerous ({description}): {}",
                preview(command)
            );
            let question = ApprovalRequest {
                tool_name: TOOL,
                description: &shown,
                scope: ApprovalScope::Permanent(pending[0]),
            };
            return match approvals.decide(session, &question, Some(prompt)).await {
                ApprovalDecision::Approved => Verdict::Run {
                    note: Some(format!(
                        "Command required approval ({description}) and was approved by the user."
                    )),
                },
                ApprovalDecision::Denied => Verdict::Block(format!(
                    "Command denied: {description}. Use the approval prompt to allow it, or rephrase the command."
                )),
                ApprovalDecision::TimedOut => {
                    Verdict::Block("No human response arrived before the approval deadline.".into())
                }
                ApprovalDecision::StorageUnavailable => {
                    Verdict::Block("The profile approval store could not be accessed.".into())
                }
                ApprovalDecision::Unavailable => {
                    Verdict::Block(unattended_message(context, &description))
                }
            };
        }
        let mode = self.mode(context).await;
        if mode == UnattendedMode::Approve {
            return Verdict::Run { note: None };
        }
        Verdict::Block(unattended_message(context, &description))
    }

    async fn mode(&self, context: ApprovalContext) -> UnattendedMode {
        let profile = self.profile.clone();
        let policy = tokio::task::spawn_blocking(move || {
            profile_config::read_config(&profile)
                .ok()
                .and_then(|source| ApprovalPolicy::parse(&source).ok())
        })
        .await
        .ok()
        .flatten();
        policy.map_or(UnattendedMode::Deny, |policy| match context {
            ApprovalContext::SingleQuery => policy.single_query_mode,
            ApprovalContext::UnattendedPlatform => policy.unattended_mode,
            ApprovalContext::Cron => policy.cron_mode,
        })
    }

    /// Every permanent rule of the profile: imported `command_allowlist` entries and
    /// grants saved by an `always` answer.
    async fn grants(&self) -> Result<Vec<String>, ()> {
        let store = hermes_sqlite::SqliteApprovalGrants::open(self.profile.clone())
            .await
            .map_err(drop)?;
        let all = store.list().await.map_err(drop)?;
        Ok(all
            .into_iter()
            .filter(|(tool, _)| tool == "command_allowlist" || tool == TOOL)
            .map(|(_, rule)| rule)
            .collect())
    }

    pub async fn invoke(&self, call: &hermes_contracts::ToolCall) -> String {
        let request = match request(&call.arguments, &self.cwd) {
            Ok(request) => request,
            Err(result) => return result,
        };
        let verdict = self
            .verdicts
            .lock()
            .ok()
            .and_then(|mut verdicts| verdicts.remove(&call.id));
        let note = match verdict {
            Some(Verdict::Run { note }) => note,
            Some(Verdict::Block(message)) => return error_json(&message, Some("blocked")),
            None => {
                return error_json(
                    "Command denied: no approval verdict was recorded for this call.",
                    Some("blocked"),
                );
            }
        };
        let cwd = request.workdir.clone().unwrap_or_else(|| self.cwd.clone());
        if let Some(options) = &request.background {
            return self.spawn_background(&request.command, &cwd, options, note);
        }
        match self
            .backend
            .execute(&request.command, &cwd, request.timeout)
            .await
        {
            Ok(outcome) => finalize(&request.command, outcome, note),
            Err(error) => error_json(
                &crate::redact::file_line(&format!("Command execution failed: {error}")),
                None,
            ),
        }
    }
}

const SILENT_BACKGROUND_HINT: &str = "background=true without notify_on_complete=true means this process runs SILENTLY — you will not be told when it exits. If this is a bounded task (test suite, build, CI poller, deploy, anything with a defined end), you almost certainly wanted notify_on_complete=true so the system pings you on exit. Re-launch with notify_on_complete=true, or call process_manage(action='poll') / process_manage(action='wait') yourself to learn the outcome. Only ignore this hint for genuine long-lived processes that never exit (servers, watchers, daemons).";

const ASYNC_UNSUPPORTED_NOTE: &str = "notify_on_complete / watch_patterns are not available in this session — it cannot receive an async completion after the turn ends (a one-shot runner such as `hermes -z`, a /bg background task, a cron job, a Kanban worker, a hosted agent, or a stateless HTTP endpoint). The process is running in the background; retrieve its result with process_manage(action='poll') or process_manage(action='wait').";

const PROMOTED_NOTE_POLL_ONLY: &str = "Requested foreground timeout {requested}s exceeds the {cap}s cap, so this command was started as a tracked background process instead of being refused. Do NOT re-run it. This session cannot receive completion notifications, so poll it with process_manage(action=\"poll\", session_id=...) until it exits.";

const PTY_UNSUPPORTED_NOTE: &str =
    "pty=true is not supported by this port, so the process runs in pipe mode without stdin.";

impl Terminal {
    /// `spawn_background_process`: start a tracked process and return its result. No
    /// notification can reach a later turn here, so `notify` and patterns are reported as
    /// unsupported, as upstream does for a session without async delivery.
    fn spawn_background(
        &self,
        command: &str,
        cwd: &Path,
        options: &Background,
        approval: Option<String>,
    ) -> String {
        if options.persist {
            return error_json(
                "persist_on_release is not supported by this port: background processes end with the session.",
                Some("error"),
            );
        }
        let process = match self.registry.spawn(command, cwd) {
            Ok(process) => process,
            Err(error) => {
                return json!({
                    "output": "",
                    "exit_code": -1,
                    "error": background::redact(&format!("Failed to start background process: {error}")),
                })
                .to_string();
            }
        };
        let mut result = json!({
            "output": "Background process started",
            "session_id": process.id(),
            "pid": process.pid(),
            "exit_code": 0,
            "error": null,
        });
        if let Some(note) = approval {
            result["approval"] = json!(note);
        }
        if options.pty {
            result["pty_note"] = json!(PTY_UNSUPPORTED_NOTE);
        }
        if !options.notify && !options.patterns {
            result["hint"] = json!(SILENT_BACKGROUND_HINT);
        }
        if options.notify || options.patterns {
            result["notify_on_complete"] = json!(false);
            result["notify_unsupported"] = json!(ASYNC_UNSUPPORTED_NOTE);
        }
        if options.heartbeat > 0 {
            result["heartbeat_ignored"] =
                json!("heartbeat needs notify=true delivery, which this session cannot receive");
        }
        if let Some(requested) = options.promoted_from {
            result["promoted_from_foreground"] = json!(
                PROMOTED_NOTE_POLL_ONLY
                    .replace("{requested}", &requested.to_string())
                    .replace("{cap}", &FOREGROUND_MAX_TIMEOUT.to_string())
            );
        }
        result.to_string()
    }
}

fn unattended_message(context: ApprovalContext, description: &str) -> String {
    let (clause, scope, key) = context.clause();
    format!(
        "BLOCKED: Command flagged as dangerous ({description}) but {clause}. Find an alternative approach that avoids this command. To allow dangerous commands {scope}, set approvals.{key}: approve in config.yaml."
    )
}

fn thousands(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Upstream's `truncate_head_tail`: 40 percent head, 60 percent tail, notice on top.
/// `omitted_extra` counts characters the bounded capture already dropped.
pub fn truncate(text: &str, limit: usize, omitted_extra: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let total = chars.len() + omitted_extra;
    if total <= limit {
        return text.to_owned();
    }
    let head = limit * 4 / 10;
    let tail = limit - head;
    let head_text: String = chars.iter().take(head).collect();
    let tail_text: String = chars[chars.len().saturating_sub(tail)..].iter().collect();
    let omitted = total - head - tail;
    format!(
        "{head_text}\n\n... [OUTPUT TRUNCATED - {} chars omitted out of {} total] ...\n\n{tail_text}",
        thousands(omitted),
        thousands(total)
    )
}

fn strip_ansi(text: &str) -> String {
    use std::sync::LazyLock;
    static ANSI: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-Z\\-_]",
        )
        .expect("ansi pattern")
    });
    ANSI.replace_all(text, "").into_owned()
}

fn signal_note(code: i64) -> Option<String> {
    let notes: &[(i64, &str)] = &[
        (3, "SIGQUIT (quit from keyboard)"),
        (
            4,
            "SIGILL (illegal instruction — corrupt binary or wrong architecture)",
        ),
        (
            6,
            "SIGABRT (abort — assertion failure, fatal runtime error, or glibc abort)",
        ),
        (
            7,
            "SIGBUS (bus error — misaligned or unmapped memory access)",
        ),
        (
            8,
            "SIGFPE (fatal arithmetic error, e.g. integer division by zero)",
        ),
        (
            9,
            "SIGKILL — often the kernel OOM killer on memory exhaustion, or an explicit kill -9",
        ),
        (11, "SIGSEGV (segmentation fault — the program crashed)"),
        (
            13,
            "SIGPIPE (wrote to a closed pipe — e.g. output piped to a reader that exited)",
        ),
        (
            15,
            "SIGTERM (terminated — kill/timeout or shutdown requested it to stop)",
        ),
        (24, "SIGXCPU (CPU time limit exceeded)"),
        (25, "SIGXFSZ (file size limit exceeded)"),
    ];
    let find = |signal: i64| {
        notes
            .iter()
            .find(|(number, _)| *number == signal)
            .map(|(_, note)| *note)
    };
    if code < 0 {
        let signal = -code;
        if signal == 2 {
            return None;
        }
        return Some(match find(signal) {
            Some(note) => format!("Command terminated by signal {signal}: {note}"),
            None => format!("Command terminated by signal {signal}"),
        });
    }
    if code > 128
        && let Some(note) = find(code - 128)
    {
        return Some(format!(
            "Exit code {code} usually means the command was terminated by signal {}: {note}",
            code - 128
        ));
    }
    None
}

fn exit_meaning(command: &str, code: i64) -> Option<String> {
    if code == 0 {
        return None;
    }
    if let Some(note) = signal_note(code) {
        return Some(note);
    }
    let last = command
        .split(['|', ';', '&'])
        .map(str::trim)
        .rfind(|segment| !segment.is_empty())
        .unwrap_or(command);
    let base = last
        .split_whitespace()
        .find(|word| !word.contains('=') || word.starts_with('-'))
        .and_then(|word| word.rsplit('/').next())
        .unwrap_or("");
    let note = match (base, code) {
        ("grep" | "egrep" | "fgrep" | "rg" | "ag" | "ack", 1) => "No matches found (not an error)",
        ("diff" | "colordiff", 1) => "Files differ (expected, not an error)",
        ("test" | "[", 1) => "Condition evaluated to false (expected, not an error)",
        ("find", 1) => "Some directories were inaccessible (partial results may still be valid)",
        ("curl", 6) => "Could not resolve host",
        ("curl", 7) => "Failed to connect to host",
        ("curl", 22) => "HTTP response code indicated error (e.g. 404, 500)",
        ("curl", 28) => "Operation timed out",
        ("git", 1) => "Non-zero exit (often normal — e.g. 'git diff' returns 1 when files differ)",
        _ => return None,
    };
    Some(note.to_owned())
}

/// Truncate, strip ANSI, redact, and wrap the outcome as upstream's JSON envelope.
fn finalize(command: &str, outcome: RawOutcome, approval: Option<String>) -> String {
    let output = truncate(&outcome.output, 50_000, outcome.dropped_chars);
    let output = strip_ansi(&output);
    let output: String = output
        .split('\n')
        .map(|line| crate::redact::file_line(line).into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let output = output.trim().to_owned();
    let mut result = json!({
        "output": output,
        "exit_code": outcome.exit_code,
        "error": null,
    });
    if let Some(note) = approval {
        result["approval"] = json!(note);
    }
    if let Some(meaning) = exit_meaning(command, outcome.exit_code) {
        result["exit_code_meaning"] = json!(meaning);
    }
    result.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_matches_upstream_shape() {
        let schema = definition();
        assert_eq!(schema["name"], "terminal");
        assert_eq!(schema["parameters"]["required"], json!(["command"]));
        assert!(
            schema["parameters"]["properties"]["timeout"]["description"]
                .as_str()
                .unwrap()
                .contains("foreground max 600")
        );
    }

    #[test]
    fn truncation_keeps_head_and_tail_with_upstream_notice() {
        let text = "a".repeat(40_000) + &"b".repeat(40_000);
        let cut = truncate(&text, 50_000, 0);
        assert!(cut.starts_with(&"a".repeat(20_000)));
        assert!(cut.ends_with(&"b".repeat(30_000)));
        assert!(
            cut.contains("... [OUTPUT TRUNCATED - 30,000 chars omitted out of 80,000 total] ...")
        );
        assert_eq!(truncate("short", 50_000, 0), "short");
    }

    #[test]
    fn rejects_background_and_invalid_arguments() {
        let cwd = Path::new("/");
        for arguments in [
            json!({"command": "ls", "pty": true}),
            json!({"command": "ls", "timeout": 0}),
            json!({"command": 5}),
            json!({"command": "sleep 5 &"}),
            json!({"command": "ls", "workdir": "relative"}),
        ] {
            assert!(request(&arguments, cwd).is_err(), "{arguments}");
        }
        assert!(request(&json!({"command": "echo a && echo b 2>&1"}), cwd).is_ok());
    }

    #[test]
    fn background_and_promoted_calls_validate() {
        let cwd = Path::new("/");
        let plain = request(&json!({"command": "ls", "background": true}), cwd).unwrap();
        let options = plain.background.unwrap();
        assert!(!options.notify && !options.patterns);
        let notified = request(
            &json!({"command": "ls", "background": true, "notify": true}),
            cwd,
        )
        .unwrap();
        assert!(notified.background.unwrap().notify);
        let watched = request(
            &json!({"command": "ls", "background": true, "notify": ["ready"]}),
            cwd,
        )
        .unwrap();
        assert!(watched.background.unwrap().patterns);
        let promoted = request(&json!({"command": "ls", "timeout": 601}), cwd).unwrap();
        let options = promoted.background.unwrap();
        assert!(options.notify);
        assert_eq!(options.promoted_from, Some(601));
        assert!(
            request(&json!({"command": "ls", "timeout": 600}), cwd)
                .unwrap()
                .background
                .is_none()
        );
        // A promoted call still refuses shell-level backgrounding.
        assert!(request(&json!({"command": "nohup ls", "timeout": 601}), cwd).is_err());
    }
}

#[cfg(test)]
mod backend_selection_tests {
    use super::*;

    #[test]
    fn reads_config_and_the_env_override() {
        let temporary = tempfile::tempdir().unwrap();
        let profile = temporary.path();
        assert_eq!(configured_backend(profile), "local");
        std::fs::write(
            profile.join("config.yaml"),
            "terminal:\n  backend: docker\n",
        )
        .unwrap();
        assert_eq!(configured_backend(profile), "docker");
        std::fs::write(profile.join(".env"), "TERMINAL_ENV=ssh\n").unwrap();
        assert_eq!(configured_backend(profile), "ssh");
    }

    #[test]
    fn unported_backends_are_unavailable_with_a_reason() {
        let temporary = tempfile::tempdir().unwrap();
        let profile = temporary.path();
        assert!(backend_available(profile));
        std::fs::write(
            profile.join("config.yaml"),
            "terminal:\n  backend: docker\n",
        )
        .unwrap();
        assert!(!backend_available(profile));
        assert!(
            backend_for_profile(profile)
                .err()
                .unwrap()
                .contains("docker terminal backend is not ported")
        );
        std::fs::write(
            profile.join("config.yaml"),
            "terminal:\n  backend: firecracker\n",
        )
        .unwrap();
        assert!(
            backend_for_profile(profile)
                .err()
                .unwrap()
                .contains("Unknown TERMINAL_ENV 'firecracker'")
        );
    }
}
