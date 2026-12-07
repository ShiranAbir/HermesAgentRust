//! The `process_manage` tool of upstream `tools/process_manage_tool.py`.

use serde_json::{Value, json};

use super::background::Registry;

pub const TOOL: &str = "process_manage";

const DESCRIPTION: &str = "Poll, wait on, send input to, or kill terminal(background=true) processes. Completed results remain retrievable by session_id when resuming their owning conversation (up to 7 days, newest 64 results per profile; rolling output tail). poll: status + new output. log: full output, paged. wait: block until exit or timeout (partial output on timeout). write vs submit: submit appends Enter — use it to answer prompts; write sends raw bytes, no newline. close: EOF stdin. kill: terminate. handoff (subagents only): transfer a running process you started to your parent agent, which then receives its completion; `data` = one sentence on its purpose. Subagent-owned processes are otherwise killed when the subagent finishes and their notifications never reach the parent.";

/// The model-facing definition, exactly upstream's `PROCESS_SCHEMA`.
pub fn definition() -> Value {
    json!({
        "name": TOOL,
        "description": DESCRIPTION,
        "parameters": {
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["list", "poll", "log", "wait", "kill", "write", "submit", "close", "handoff"]
                },
                "session_id": {
                    "type": "string",
                    "description": "From terminal background output; any unique prefix works ('4dae' for proc_4dae56ca81f6). Required except for 'list'."
                },
                "data": {
                    "type": "string",
                    "description": "Stdin text for write/submit; purpose sentence for handoff."
                },
                "timeout": {
                    "type": "integer",
                    "description": "Max seconds for 'wait'.",
                    "minimum": 1
                },
                "offset": {
                    "type": "integer",
                    "description": "Log line offset (default: last 200)."
                },
                "acknowledge": {
                    "type": "boolean",
                    "description": "'poll' on an exited process: you handled its result, so skip its notify_on_complete turn."
                },
                "limit": {
                    "type": "integer",
                    "description": "Max log lines.",
                    "minimum": 1
                }
            },
            "required": ["action"]
        }
    })
}

fn tool_error(message: &str) -> String {
    json!({"error": message}).to_string()
}

/// Python `str()` of a JSON scalar, as upstream coerces `session_id`.
fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        other => other.to_string(),
    }
}

fn integer(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    value
        .as_i64()
        .or_else(|| value.as_f64().map(|float| float as i64))
}

pub async fn invoke(registry: &Registry, arguments: &Value) -> String {
    let args = arguments.as_object().cloned().unwrap_or_default();
    let action = args.get("action").map(text).unwrap_or_default();
    let session_id = args
        .get("session_id")
        .filter(|value| !value.is_null())
        .map(text)
        .unwrap_or_default();
    if action == "list" {
        return registry.list().to_string();
    }
    if action == "handoff" {
        if session_id.is_empty() {
            return tool_error("session_id is required for handoff");
        }
        return json!({"error": "handoff is only available to a running subagent with a live parent; you are not one."}).to_string();
    }
    let known = ["poll", "log", "wait", "kill", "write", "submit", "close"];
    if known.contains(&action.as_str()) {
        if session_id.is_empty() {
            return tool_error(&format!("session_id is required for {action}"));
        }
        let result = match action.as_str() {
            "poll" => registry.poll(&session_id),
            "log" => {
                let limit = match args.get("limit") {
                    None | Some(Value::Null) => 200,
                    other => integer(other).unwrap_or(200),
                };
                registry.read_log(&session_id, integer(args.get("offset")), limit)
            }
            "wait" => {
                registry
                    .wait(&session_id, integer(args.get("timeout")))
                    .await
            }
            "kill" => registry.kill(&session_id).await,
            _ => registry.stdin(&session_id),
        };
        return result.to_string();
    }
    tool_error(&format!(
        "Unknown process action: {action}. Use: list, poll, log, wait, kill, write, submit, close, handoff"
    ))
}
