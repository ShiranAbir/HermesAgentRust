//! Markdown/QMD session export (`sessions export --format qmd`).
//!
//! Ports the single-session slice of `hermes_cli/session_export_md.py`: YAML frontmatter, a
//! titled message transcript and an export-verification section whose SHA256 covers the body with
//! the digest line set to `pending`. `verify` re-checks that digest and the identity lines so
//! `sessions export --delete-after-verified` deletes only a verified file. Lineage exports and the
//! title-slug filename remain gaps.

use hermes_contracts::Message;
use hermes_sqlite::SessionExportMetadata;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::save_transcript::redact_value;

const EXPORTER_VERSION: &str = "hermes sessions export (md/qmd) v1";
const SHA_PLACEHOLDER: &str = "__SHA256_PLACEHOLDER__";

fn iso(stamp: Option<f64>) -> String {
    stamp
        .and_then(|stamp| chrono::DateTime::from_timestamp(stamp as i64, 0))
        .map(|instant| instant.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

fn frontmatter_line(key: &str, value: Value) -> String {
    let shown = match value {
        Value::String(text) => serde_json::to_string(&text).unwrap_or_default(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        Value::Array(_) | Value::Object(_) => serde_json::to_string(&value).unwrap_or_default(),
        Value::Null => "null".to_owned(),
    };
    format!("{key}: {shown}")
}

fn heading(message: &Value) -> &'static str {
    match message.get("role").and_then(Value::as_str) {
        Some("user") => "### User",
        Some("assistant") => "### Assistant",
        Some("assistant_tool_calls") => "### Assistant (tool calls)",
        Some("tool") => "### Tool",
        _ => "### Message",
    }
}

fn render_message(message: &Value) -> String {
    let mut parts = vec![heading(message).to_owned()];
    if let Some(content) = message.get("content").and_then(Value::as_str)
        && !content.trim().is_empty()
    {
        parts.push(content.trim_end().to_owned());
    }
    if let Some(calls) = message.get("calls").and_then(Value::as_array) {
        parts.push("```json".to_owned());
        parts.push(serde_json::to_string_pretty(&Value::Array(calls.clone())).unwrap_or_default());
        parts.push("```".to_owned());
    }
    parts.join("\n")
}

/// Verify a rendered export against its digest marker and identity lines.
pub fn verify(text: &str, session_id: &str, message_count: usize) -> Result<(), String> {
    let prefix = "- SHA256 of exported body: `";
    let start = text.find(prefix).ok_or("sha256 marker missing")? + prefix.len();
    let end = text[start..].find('`').ok_or("sha256 marker malformed")? + start;
    let recorded = &text[start..end];
    if !text.contains(&format!("- Session id: `{session_id}`")) {
        return Err("session id mismatch".to_owned());
    }
    if !text.contains(&format!("- Exported messages: `{message_count}`")) {
        return Err("message count mismatch".to_owned());
    }
    let pending = format!("{}{}{}", &text[..start], "pending", &text[end..]);
    let digest = Sha256::digest(pending.as_bytes());
    let hex = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if hex != recorded {
        return Err("sha256 mismatch".to_owned());
    }
    Ok(())
}

/// Redact one metadata string with the native redactor when `--redact` is on.
fn redact_text(text: String, redact: bool) -> String {
    if !redact {
        return text;
    }
    let mut value = Value::String(text);
    redact_value(&mut value);
    value.as_str().unwrap_or_default().to_owned()
}

/// Render one session as QMD/Markdown with frontmatter and a verification digest.
pub fn render(
    messages: &[Message],
    session_id: &str,
    metadata: Option<&SessionExportMetadata>,
    redact: bool,
) -> String {
    let metadata = metadata.cloned().unwrap_or_default();
    let exported_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let session_id = redact_text(session_id.to_owned(), redact);
    let title = redact_text(
        metadata
            .title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| session_id.clone()),
        redact,
    );
    let source = metadata
        .source
        .clone()
        .map(|value| redact_text(value, redact));
    let model = metadata
        .model
        .clone()
        .map(|value| redact_text(value, redact));
    let provider = metadata
        .provider
        .clone()
        .map(|value| redact_text(value, redact));
    let cwd = metadata.cwd.clone().map(|value| redact_text(value, redact));
    let fields = [
        ("session_id", Value::String(session_id.clone())),
        ("title", Value::String(title.clone())),
        (
            "source",
            source.clone().map(Value::String).unwrap_or(Value::Null),
        ),
        ("created_at", Value::String(iso(metadata.started_at))),
        (
            "updated_at",
            Value::String(iso(metadata.last_active.or(metadata.ended_at))),
        ),
        ("ended_at", Value::String(iso(metadata.ended_at))),
        (
            "model",
            model.clone().map(Value::String).unwrap_or(Value::Null),
        ),
        (
            "provider",
            provider.clone().map(Value::String).unwrap_or(Value::Null),
        ),
        ("cwd", cwd.clone().map(Value::String).unwrap_or(Value::Null)),
        ("archived", Value::Bool(metadata.archived)),
        ("message_count", json!(metadata.message_count)),
        ("tool_call_count", json!(metadata.tool_call_count)),
        ("format", Value::String("qmd".to_owned())),
        ("exported_at", Value::String(exported_at.clone())),
        ("exporter", Value::String(EXPORTER_VERSION.to_owned())),
    ];
    let mut parts = vec!["---".to_owned()];
    for (key, value) in fields {
        parts.push(frontmatter_line(key, value));
    }
    parts.push("---".to_owned());
    parts.push(String::new());
    parts.push(format!("# {title}"));
    parts.push(format!("Session ID: `{session_id}`"));
    if let Some(source) = &source {
        parts.push(format!("Source: `{source}`"));
    }
    if let Some(cwd) = &cwd {
        parts.push(format!("Working directory: `{cwd}`"));
    }
    parts.push(String::new());
    parts.push("## Messages".to_owned());
    parts.push(String::new());
    if messages.is_empty() {
        parts.push("_No messages in this session._".to_owned());
    } else {
        for message in messages {
            let mut value = serde_json::to_value(message).unwrap_or(Value::Null);
            if redact {
                redact_value(&mut value);
            }
            parts.push(render_message(&value));
            parts.push(String::new());
        }
    }
    parts.push("## Export verification".to_owned());
    parts.push(format!("- Session id: `{session_id}`"));
    parts.push(format!("- Exported messages: `{}`", messages.len()));
    parts.push(format!(
        "- Source DB message count at export: `{}`",
        metadata.message_count
    ));
    parts.push(format!("- Exported at: `{exported_at}`"));
    parts.push(format!("- SHA256 of exported body: `{SHA_PLACEHOLDER}`"));
    let body = parts.join("\n").trim_end().to_owned() + "\n";
    let pending = body.replace(SHA_PLACEHOLDER, "pending");
    let digest = Sha256::digest(pending.as_bytes());
    let hex = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    body.replace(SHA_PLACEHOLDER, &hex)
}
