//! Deterministic handoff used when the summary request fails (`_build_static_fallback_summary`).

use hermes_contracts::Message;
use serde_json::Value;

use super::{
    HISTORICAL_TASK_HEADING, NO_USER_TASK_SENTINEL, SYNTHETIC_USER_PREFIXES, calls_of, char_len,
    elide_middle, is_summary, py_repr, strip_summary_prefix, text_of,
};

const FALLBACK_PREVIOUS_SUMMARY_MAX_CHARS: usize = 3_000;
const FALLBACK_TURN_MAX_CHARS: usize = 700;
const FALLBACK_SUMMARY_MAX_CHARS: usize = 8_000;
const PATH_LIMIT: usize = 12;

fn elide(text: &str, limit: usize) -> String {
    if char_len(text) <= limit {
        return text.to_owned();
    }
    let head = limit * 6 / 10;
    elide_middle(text, head, limit - head)
}

fn dedupe_append(items: &mut Vec<String>, value: &str, limit: usize) {
    let value = value.trim();
    if !value.is_empty() && items.len() < limit && !items.iter().any(|item| item == value) {
        items.push(value.to_owned());
    }
}

/// `_PATH_MENTION_RE`: a path starting with `/`, `~` or a drive letter.
fn collect_path_mentions(text: &str, files: &mut Vec<String>) {
    let bytes: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < bytes.len() {
        let c = bytes[index];
        let drive = c.is_ascii_alphabetic()
            && bytes.get(index + 1) == Some(&':')
            && bytes.get(index + 2) == Some(&'\\');
        if c == '/' || c == '~' || drive {
            let mut end = index + 1;
            while end < bytes.len()
                && !bytes[end].is_whitespace()
                && !"`'\")]}<>".contains(bytes[end])
            {
                end += 1;
            }
            let candidate: String = bytes[index..end].iter().collect();
            let candidate = candidate.trim_end_matches(['.', ',', ':', ';']);
            if candidate.chars().count() > 1 {
                dedupe_append(files, candidate, PATH_LIMIT);
            }
            index = end;
        } else {
            index += 1;
        }
    }
}

fn collect_paths(value: &Value, files: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, item) in map {
                if matches!(
                    key.as_str(),
                    "path" | "workdir" | "file_path" | "output_path"
                ) && let Some(text) = item.as_str()
                {
                    dedupe_append(files, text, PATH_LIMIT);
                }
                collect_paths(item, files);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_paths(item, files)),
        Value::String(text) => collect_path_mentions(text, files),
        _ => {}
    }
}

fn redact_tokens(text: &str) -> String {
    // `\bgh[pousr]_[A-Za-z0-9_]{8,}\b` followed by the looser `gh[pousr]_[A-Za-z0-9_.-]+`.
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let boundary =
            index == 0 || !(chars[index - 1].is_alphanumeric() || chars[index - 1] == '_');
        if boundary
            && chars[index] == 'g'
            && chars.get(index + 1) == Some(&'h')
            && chars.get(index + 2).is_some_and(|c| "pousr".contains(*c))
            && chars.get(index + 3) == Some(&'_')
        {
            let mut end = index + 4;
            while end < chars.len()
                && (chars[end].is_ascii_alphanumeric() || "_.-".contains(chars[end]))
            {
                end += 1;
            }
            out.push_str("[REDACTED]");
            index = end;
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

/// One-line, redacted, length-capped rendering of a turn (`_compact_fallback_turn`).
fn compact_turn(text: &str, redact: fn(&str) -> String) -> String {
    let text = redact_tokens(&redact(text));
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    redact_tokens(&elide(&text, FALLBACK_TURN_MAX_CHARS))
}

fn bullets(items: &[String], limit: usize) -> String {
    let mut unique: Vec<&str> = Vec::new();
    for item in items {
        let item = item.trim();
        if !item.is_empty() && !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique.truncate(limit);
    if unique.is_empty() {
        "None.".to_owned()
    } else {
        unique
            .iter()
            .map(|item| format!("- {item}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn is_synthetic_user(text: &str) -> bool {
    let text = text.trim();
    SYNTHETIC_USER_PREFIXES
        .iter()
        .any(|prefix| text.starts_with(prefix))
}

fn mentions_failure(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.split(|c: char| !c.is_alphanumeric()).any(|word| {
        matches!(
            word,
            "error" | "failed" | "exception" | "traceback" | "timeout" | "fatal"
        )
    }) || lower.contains("timed out")
}

/// Locally extractable handoff for `turns` (user asks, actions, files, blockers, last turns).
pub fn build_static_fallback_summary(
    turns: &[Message],
    previous_summary: Option<&str>,
    reason: Option<&str>,
    redact: fn(&str) -> String,
) -> String {
    let mut user_asks: Vec<String> = Vec::new();
    let mut assistant_actions: Vec<String> = Vec::new();
    let mut tool_actions: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    let mut blockers: Vec<String> = Vec::new();
    let mut last_turns: Vec<String> = Vec::new();
    let mut call_names: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for message in turns {
        for call in calls_of(message) {
            call_names.insert(&call.id, &call.name);
            collect_paths(&call.arguments, &mut files);
        }
    }
    for message in turns {
        let role = match message {
            Message::User { .. } => "user",
            Message::Assistant { .. } | Message::AssistantToolCalls { .. } => "assistant",
            Message::Tool { .. } => "tool",
        };
        let text = match message {
            Message::User { content } => {
                compact_turn(&super::scaffold::typed_user_text(content), redact)
            }
            _ => compact_turn(text_of(message), redact),
        };
        collect_path_mentions(&text, &mut files);
        let synthetic = role == "user" && (is_summary(message) || is_synthetic_user(&text));
        let tool_names: Vec<&str> = calls_of(message)
            .iter()
            .take(6)
            .map(|call| call.name.as_str())
            .collect();
        let mut turn_text = text.clone();
        if !tool_names.is_empty() {
            let prefix = format!("tool calls: {}", tool_names.join(", "));
            turn_text = if turn_text.is_empty() {
                prefix
            } else {
                format!("{prefix}; {turn_text}")
            };
        }
        if !turn_text.trim().is_empty() {
            let label = if synthetic {
                "INTERNAL CONTEXT".to_owned()
            } else {
                role.to_uppercase()
            };
            last_turns.push(format!("{label}: {}", turn_text.trim()));
            if last_turns.len() > 8 {
                last_turns.remove(0);
            }
        }
        let short = if char_len(&text) > 600 {
            let chars: Vec<char> = text.chars().collect();
            let head: String = chars[..420].iter().collect();
            let tail: String = chars[chars.len() - 160..].iter().collect();
            format!("{} ... {}", head.trim_end(), tail.trim_start())
        } else {
            text.clone()
        };
        match message {
            Message::User { .. } if !synthetic && !short.is_empty() => user_asks.push(short),
            Message::Assistant { .. } if !short.is_empty() => assistant_actions.push(short),
            Message::AssistantToolCalls { .. } => {
                assistant_actions.push(format!("Called tool(s): {}", tool_names.join(", ")));
            }
            Message::Tool { tool_call_id, .. } => {
                let name = call_names.get(tool_call_id.as_str()).unwrap_or(&"unknown");
                let first: String = short.chars().take(160).collect();
                tool_actions.push(format!("{name}: {first}"));
                if mentions_failure(&text) {
                    blockers.push(text.chars().take(500).collect());
                }
            }
            _ => {}
        }
    }
    let completed: Vec<String> = assistant_actions
        .into_iter()
        .chain(tool_actions)
        .take(12)
        .enumerate()
        .map(|(index, item)| format!("{}. {item}", index + 1))
        .collect();
    let active_task = user_asks.last().map_or_else(
        || NO_USER_TASK_SENTINEL.to_owned(),
        |ask| format!("User asked: {}", py_repr(ask)),
    );
    let previous_note = previous_summary
        .map(strip_summary_prefix)
        .filter(|summary| !summary.is_empty())
        .map(|summary| {
            let summary = elide(&redact(summary.trim()), FALLBACK_PREVIOUS_SUMMARY_MAX_CHARS);
            format!(
                "\n\n## Previous Summary Snapshot\n{summary}\n\nThe previous compaction summary above remains background continuity context because the latest LLM summary update failed."
            )
        })
        .unwrap_or_default();
    let reason_text = reason
        .map(|reason| format!(" Summary failure reason: {reason}."))
        .unwrap_or_default();
    let completed_text = if completed.is_empty() {
        "None recoverable from compacted turns.".to_owned()
    } else {
        completed.join("\n")
    };
    let body = format!(
        "{HISTORICAL_TASK_HEADING}\n{active_task}\n\n## Goal\nRecovered from a deterministic fallback because the LLM context summarizer was unavailable. Continue from the protected recent messages after this summary and use current file/system state for exact details.{previous_note}\n\n## Constraints & Preferences\n- This fallback was generated locally without an LLM summary call.\n- Secrets and credentials were redacted before preservation.\n- The summary may be incomplete; prefer verifying current files, git state, processes, and test results instead of assuming omitted details.\n\n## Completed Actions\n{completed_text}\n\n## Active State\nUnknown from deterministic fallback. Inspect current repository/session state if needed.\n\n## Blocked\n{}\n\n## Key Decisions\nNone recoverable from deterministic fallback.\n\n## Resolved Questions\nNone recoverable from deterministic fallback.\n\n## Relevant Files\n{}\n\n## Last Dropped Turns\n{}\n\n## Critical Context\nSummary generation was unavailable, so this is a best-effort deterministic fallback for {} compacted message(s).{reason_text}",
        bullets(&blockers, 5),
        bullets(&files, 12),
        bullets(&last_turns, 8),
        turns.len(),
    );
    elide(&redact(body.trim()), FALLBACK_SUMMARY_MAX_CHARS)
}
