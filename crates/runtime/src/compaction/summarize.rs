//! One-line summaries of old tool results, ported from the pinned upstream
//! `_summarize_tool_result` family (`agent/context_compressor.py` and
//! `agent/context_compressor_prune.py` at 403e21026342e4fb5856fee10926213e10b9e678).
//!
//! Only the tools this port offers have a specialized summarizer: `terminal`, `read_file`,
//! `write_file`, `search_files`, `patch`, `memory`, `todo_list` and `process_manage`. Every other
//! tool takes the generic stub. Argument maps do not keep Python's insertion order, so a generic
//! stub over several arguments is not produced here (see `generic_stub`).

use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Map, Value};

use super::{PRUNE_MIN_CHARS, py_repr, thousands};

/// Tools with a specialized upstream summarizer that this port does not have yet. Their old
/// results stay whole until the matching tool exists.
pub(super) fn has_unported_summarizer(name: &str) -> bool {
    matches!(
        name,
        "browser_navigate"
            | "browser_click"
            | "browser_snapshot"
            | "browser_type"
            | "browser_scroll"
            | "browser_vision"
            | "web_search"
            | "web_extract"
            | "delegate_task"
            | "execute_code"
            | "skill_view"
            | "skills_list"
            | "skill_manage"
            | "vision_analyze"
            | "clarify"
            | "text_to_speech"
            | "cronjob_manage"
    )
}

fn is_py_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

/// Python `str.split()` joined by one space.
pub(super) fn collapse(text: &str) -> String {
    text.split(is_py_space)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Python `str.splitlines()`.
fn py_splitlines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        let is_break = matches!(
            c,
            '\n' | '\r'
                | '\u{b}'
                | '\u{c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if !is_break {
            continue;
        }
        lines.push(&text[start..index]);
        let mut end = index + c.len_utf8();
        if c == '\r'
            && let Some(&(next, '\n')) = chars.peek()
        {
            end = next + 1;
            chars.next();
        }
        start = end;
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn take_chars(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

/// Python `str(value)` of a parsed JSON value.
pub(super) fn py_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => py_value_repr(other),
    }
}

fn py_value_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => py_repr(text),
        Value::Array(items) => {
            let items: Vec<_> = items.iter().map(py_value_repr).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(map) => {
            let items: Vec<_> = map
                .iter()
                .map(|(key, value)| format!("{}: {}", py_repr(key), py_value_repr(value)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

fn py_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::Bool(true)) => true,
    }
}

/// `args.get(key, default)` rendered by `str()`.
fn arg_or(args: &Map<String, Value>, key: &str, default: &str) -> String {
    args.get(key).map_or_else(|| default.to_owned(), py_str)
}

/// Upstream `_str_arg`: a missing or null argument is the empty string.
fn str_arg(args: &Map<String, Value>, key: &str) -> String {
    match args.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(value) => py_str(value),
    }
}

fn json_dict(text: &str) -> Map<String, Value> {
    if text.is_empty() {
        return Map::new();
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// `" {label}: {reason}"` on one line, or `" {label}"` when there is no message.
fn failure_suffix(reason: Option<&Value>, label: &str) -> String {
    let preview = if py_truthy(reason) {
        take_chars(&collapse(&py_str(reason.unwrap_or(&Value::Null))), 80)
    } else {
        String::new()
    };
    if preview.is_empty() {
        format!(" {label}")
    } else {
        format!(" {label}: {preview}")
    }
}

fn payload_failure_suffix(payload: &Map<String, Value>) -> String {
    let error = payload.get("error");
    if !py_truthy(error) && payload.get("success") != Some(&Value::Bool(false)) {
        return String::new();
    }
    failure_suffix(error, "FAILED")
}

fn result_failure_suffix(content: &str) -> String {
    payload_failure_suffix(&json_dict(content))
}

/// Upstream `_summarize_refused_tool_result`: a call an approval or write guard refused.
fn refused_summary(tool_name: &str, args: &Map<String, Value>, content: &str) -> Option<String> {
    let payload = json_dict(content);
    let status = payload.get("status").and_then(Value::as_str);
    let mut error = match payload.get("error") {
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    };
    if error.is_empty() && content.trim_start().starts_with("BLOCKED") {
        error = content.trim().to_owned();
    }
    let outcome = if status == Some("pending_approval") {
        "awaiting the user's approval, not run".to_owned()
    } else if !error.is_empty()
        && (status == Some("blocked") || error.trim_start().starts_with("BLOCKED"))
    {
        let mut outcome = "BLOCKED, not run".to_owned();
        if error.contains("NOT consented") {
            outcome.push_str(
                "; the user did NOT consent, do not retry or reach the same outcome another way",
            );
        }
        outcome
    } else {
        return None;
    };
    let mut target = str_arg(args, "command");
    if target.is_empty() {
        target = str_arg(args, "path");
    }
    let target = if target.is_empty() {
        String::new()
    } else if target.chars().count() <= 60 {
        format!(" `{target}`")
    } else {
        format!(" `{}...`", take_chars(&target, 57))
    };
    Some(take_chars(
        &format!("[{tool_name}]{target} {outcome}"),
        PRUNE_MIN_CHARS - 1,
    ))
}

/// Upstream `tool_output_text`: the text a terminal result shows the model.
fn tool_output_text(tool_name: &str, content: &str) -> String {
    if !matches!(tool_name, "terminal" | "execute_code") || !content.trim_start().starts_with('{') {
        return content.to_owned();
    }
    let Ok(Value::Object(parsed)) = serde_json::from_str::<Value>(content) else {
        return content.to_owned();
    };
    let parts: Vec<&str> = ["output", "stdout", "result", "text"]
        .iter()
        .filter_map(|key| parsed.get(*key).and_then(Value::as_str))
        .collect();
    if parts.is_empty() {
        content.to_owned()
    } else {
        parts.join("\n")
    }
}

fn exit_code_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#""exit_code"\s*:\s*(-?\d+)"#).expect("exit code pattern"))
}

fn total_count_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#""total_count"\s*:\s*(\d+)"#).expect("total count pattern"))
}

fn terminal_stub(args: &Map<String, Value>, content: &str, mut line_count: usize) -> String {
    let command = py_splitlines(&str_arg(args, "command")).join(" ");
    let command = if command.chars().count() <= 80 {
        command
    } else {
        format!("{}...", take_chars(&command, 77))
    };
    let exit_code = exit_code_regex()
        .captures(content)
        .map_or("?".to_owned(), |captures| captures[1].to_owned());
    let output = json_dict(content)
        .get("output")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let lines: Vec<&str> = output.as_deref().map(py_splitlines).unwrap_or_default();
    if output.is_some() {
        line_count = lines.len();
    }
    let mut stub = format!(
        "[terminal] ran `{command}` -> exit {exit_code}, {line_count} {} output",
        if line_count == 1 { "line" } else { "lines" }
    );
    let last = lines
        .iter()
        .rev()
        .map(|line| line.trim())
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let used = stub.chars().count() + " | last: ".len();
    let room = 120usize.min((PRUNE_MIN_CHARS - 1).saturating_sub(used));
    if exit_code != "?" && exit_code != "0" && !last.is_empty() && room >= 20 {
        stub.push_str(" | last: ");
        stub.push_str(&take_chars(last, room));
    }
    stub
}

/// Upstream `PatchShape` read from the call arguments; `None` when they fit neither shape.
fn patch_shape(args: &Map<String, Value>) -> Option<&'static str> {
    let v4a = matches!(args.get("patch"), Some(Value::String(body)) if !body.trim().is_empty());
    let replace = py_truthy(args.get("path")) || py_truthy(args.get("old_string"));
    if v4a != replace {
        return Some(if v4a { "patch" } else { "replace" });
    }
    if !v4a {
        return None;
    }
    match args.get("mode") {
        Some(Value::String(mode)) if mode == "replace" => Some("replace"),
        Some(Value::String(mode)) if mode == "patch" => Some("patch"),
        _ => None,
    }
}

fn process_stub(args: &Map<String, Value>, content: &str) -> String {
    let mut stub = format!(
        "[process] {} session={}",
        arg_or(args, "action", "?"),
        arg_or(args, "session_id", "?")
    );
    let payload = json_dict(content);
    let mut suffix = payload_failure_suffix(&payload);
    if suffix.is_empty()
        && let Some(exit_code) = payload.get("exit_code").and_then(Value::as_i64)
        && exit_code != 0
        && payload.get("completion_reason").and_then(Value::as_str) != Some("killed")
    {
        suffix = failure_suffix(
            Some(&Value::String(format!("exit code {exit_code}"))),
            "FAILED",
        );
    }
    stub.push_str(&suffix);
    stub
}

/// The generic `[{name}]{args} ({n} chars result)` stub. `None` when the arguments cannot be
/// rendered in Python order.
fn generic_stub(
    name: &str,
    args: &Map<String, Value>,
    content: &str,
    content_len: usize,
) -> Option<String> {
    let mut rendered = String::new();
    if args.len() > 1 {
        return None;
    }
    if let Some((key, value)) = args.iter().next() {
        if matches!(value, Value::Array(_) | Value::Object(_)) {
            return None;
        }
        let preview = take_chars(&py_splitlines(&py_str(value)).join(" "), 40);
        rendered = format!(" {key}={preview}");
        if rendered.chars().count() >= 120 {
            rendered = take_chars(&rendered, 120);
        }
    }
    Some(format!(
        "[{name}]{rendered} ({} chars result){}",
        thousands(content_len),
        result_failure_suffix(content)
    ))
}

/// One-line summary of an old tool result, or `None` when the tool has an upstream
/// summarizer this port lacks or the arguments cannot be rendered in Python order.
pub(super) fn summarize_tool_result(
    name: &str,
    arguments: Option<&Value>,
    content: &str,
) -> Option<String> {
    let empty = Map::new();
    let args = match arguments {
        Some(Value::Object(map)) => map,
        _ => &empty,
    };
    if let Some(refused) = refused_summary(name, args, content) {
        return Some(refused);
    }
    if has_unported_summarizer(name) {
        return None;
    }
    let content_len = content.chars().count();
    let output_text = tool_output_text(name, content);
    let line_count = if output_text.trim().is_empty() {
        0
    } else {
        output_text.matches('\n').count() + 1
    };
    let failed = || result_failure_suffix(content);
    Some(match name {
        "terminal" => terminal_stub(args, content, line_count),
        "read_file" => format!(
            "[read_file] read {} from line {} ({} chars){}",
            arg_or(args, "path", "?"),
            arg_or(args, "offset", "1"),
            thousands(content_len),
            failed()
        ),
        "write_file" => {
            let failure = failed();
            if !failure.is_empty() {
                format!("[write_file] {}{failure}", arg_or(args, "path", "?"))
            } else {
                let lines = if py_truthy(args.get("content")) {
                    (str_arg(args, "content").matches('\n').count() + 1).to_string()
                } else {
                    "?".to_owned()
                };
                format!(
                    "[write_file] wrote to {} ({lines} lines)",
                    arg_or(args, "path", "?")
                )
            }
        }
        "search_files" => {
            let count = total_count_regex()
                .captures(content)
                .map_or("?".to_owned(), |captures| captures[1].to_owned());
            format!(
                "[search_files] {} search for '{}' in {} -> {count} matches",
                arg_or(args, "target", "content"),
                arg_or(args, "pattern", "?"),
                arg_or(args, "path", ".")
            )
        }
        "patch" => format!(
            "[patch] {} in {} ({} chars result){}",
            patch_shape(args).unwrap_or("replace"),
            arg_or(args, "path", "?"),
            thousands(content_len),
            failed()
        ),
        "memory" => format!(
            "[memory] {} on {}{}",
            arg_or(args, "action", "?"),
            arg_or(args, "target", "?"),
            failed()
        ),
        "todo_list" => "[todo] updated task list".to_owned(),
        "process_manage" => process_stub(args, content),
        _ => return generic_stub(name, args, content, content_len),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(name: &str, args: Value, content: &str) -> String {
        summarize_tool_result(name, Some(&args), content).expect("summary")
    }

    #[test]
    fn read_file_names_path_offset_and_size() {
        let body = "x".repeat(2_345);
        assert_eq!(
            run(
                "read_file",
                json!({"path": "src/a.rs", "offset": 40}),
                &body
            ),
            "[read_file] read src/a.rs from line 40 (2,345 chars)"
        );
        assert_eq!(
            run("read_file", json!({"path": "src/a.rs"}), &body),
            "[read_file] read src/a.rs from line 1 (2,345 chars)"
        );
        let failed = json!({"error": "File not found:\n  nope.txt"}).to_string();
        assert_eq!(
            run("read_file", json!({}), &failed),
            format!(
                "[read_file] read ? from line 1 ({} chars) FAILED: File not found: nope.txt",
                failed.len()
            )
        );
    }

    #[test]
    fn search_files_reports_total_count() {
        let body = format!(
            "{{\"total_count\": 12, \"matches\": \"{}\"}}",
            "m".repeat(300)
        );
        assert_eq!(
            run(
                "search_files",
                json!({"pattern": "todo", "target": "files", "path": "src"}),
                &body
            ),
            "[search_files] files search for 'todo' in src -> 12 matches"
        );
        assert_eq!(
            run("search_files", json!({"pattern": "x"}), "no count here"),
            "[search_files] content search for 'x' in . -> ? matches"
        );
    }

    #[test]
    fn write_file_counts_lines_or_reports_failure() {
        assert_eq!(
            run(
                "write_file",
                json!({"path": "a.txt", "content": "one\ntwo\nthree"}),
                "{\"bytes_written\": 13}"
            ),
            "[write_file] wrote to a.txt (3 lines)"
        );
        assert_eq!(
            run("write_file", json!({"path": "a.txt", "content": ""}), "ok"),
            "[write_file] wrote to a.txt (? lines)"
        );
        assert_eq!(
            run(
                "write_file",
                json!({"path": "a.txt", "content": "x"}),
                &json!({"error": "stale write", "success": false}).to_string()
            ),
            "[write_file] a.txt FAILED: stale write"
        );
    }

    #[test]
    fn patch_names_shape_path_and_failure() {
        assert_eq!(
            run(
                "patch",
                json!({"path": "a.rs", "old_string": "a", "new_string": "b"}),
                &"d".repeat(1_000)
            ),
            "[patch] replace in a.rs (1,000 chars result)"
        );
        assert_eq!(
            run(
                "patch",
                json!({"patch": "*** Begin Patch\n*** End Patch"}),
                &"d".repeat(10)
            ),
            "[patch] patch in ? (10 chars result)"
        );
        assert_eq!(
            run(
                "patch",
                json!({"path": "a.rs", "old_string": "a", "new_string": "b"}),
                &json!({"success": false, "error": "no match"}).to_string()
            ),
            format!(
                "[patch] replace in a.rs ({} chars result) FAILED: no match",
                json!({"success": false, "error": "no match"})
                    .to_string()
                    .len()
            )
        );
        // Both shapes without a mode fit neither: upstream reports `replace`.
        assert_eq!(
            run("patch", json!({"path": "a", "patch": "p"}), "x"),
            "[patch] replace in a (1 chars result)"
        );
        assert_eq!(
            run(
                "patch",
                json!({"path": "a", "patch": "p", "mode": "patch"}),
                "x"
            ),
            "[patch] patch in a (1 chars result)"
        );
    }

    #[test]
    fn terminal_counts_output_lines_and_keeps_failure_tail() {
        let output = (1..=500)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let ok = json!({"output": output, "exit_code": 0}).to_string();
        assert_eq!(
            run("terminal", json!({"command": "cargo test"}), &ok),
            "[terminal] ran `cargo test` -> exit 0, 500 lines output"
        );
        let failed =
            json!({"output": format!("{output}\n  error: boom  \n\n"), "exit_code": 2}).to_string();
        assert_eq!(
            run("terminal", json!({"command": "make\n  all"}), &failed),
            "[terminal] ran `make   all` -> exit 2, 502 lines output | last: error: boom"
        );
        let long = "c".repeat(100);
        let stub = run(
            "terminal",
            json!({"command": long}),
            &json!({"output": "x\n", "exit_code": 1}).to_string(),
        );
        assert_eq!(
            stub,
            format!(
                "[terminal] ran `{}...` -> exit 1, 1 line output | last: x",
                "c".repeat(77)
            )
        );
        assert_eq!(
            run("terminal", json!({"command": "ls"}), "not json"),
            "[terminal] ran `ls` -> exit ?, 1 line output"
        );
    }

    #[test]
    fn terminal_last_line_is_bounded_below_the_prune_floor() {
        let last = "e".repeat(300);
        let stub = run(
            "terminal",
            json!({"command": "run"}),
            &json!({"output": format!("a\n{last}"), "exit_code": 1}).to_string(),
        );
        assert!(stub.chars().count() < PRUNE_MIN_CHARS);
        assert!(stub.ends_with(&"e".repeat(120)));
    }

    #[test]
    fn process_manage_marks_failed_exit_but_not_kill_or_running() {
        let finished = json!({"status": "exited", "exit_code": 3}).to_string();
        assert_eq!(
            run(
                "process_manage",
                json!({"action": "poll", "session_id": "p1"}),
                &finished
            ),
            "[process] poll session=p1 FAILED: exit code 3"
        );
        let killed = json!({"exit_code": 137, "completion_reason": "killed"}).to_string();
        assert_eq!(
            run(
                "process_manage",
                json!({"action": "kill", "session_id": "p1"}),
                &killed
            ),
            "[process] kill session=p1"
        );
        let running = json!({"status": "running"}).to_string();
        assert_eq!(
            run("process_manage", json!({"action": "poll"}), &running),
            "[process] poll session=?"
        );
        let errored = json!({"error": "no such process"}).to_string();
        assert_eq!(
            run(
                "process_manage",
                json!({"action": "log", "session_id": "p9"}),
                &errored
            ),
            "[process] log session=p9 FAILED: no such process"
        );
    }

    #[test]
    fn memory_and_todo_stubs() {
        assert_eq!(
            run(
                "memory",
                json!({"action": "add", "target": "user"}),
                "{\"success\": true}"
            ),
            "[memory] add on user"
        );
        assert_eq!(
            run(
                "memory",
                json!({"target": "memory"}),
                &json!({"success": false, "error": "full"}).to_string()
            ),
            "[memory] ? on memory FAILED: full"
        );
        assert_eq!(
            run("todo_list", json!({"todos": []}), &"t".repeat(500)),
            "[todo] updated task list"
        );
    }

    #[test]
    fn refused_calls_keep_the_do_not_retry_instruction() {
        let blocked =
            json!({"status": "blocked", "error": "BLOCKED: the user NOT consented"}).to_string();
        assert_eq!(
            run("terminal", json!({"command": "rm -rf /"}), &blocked),
            "[terminal] `rm -rf /` BLOCKED, not run; the user did NOT consent, do not retry or reach the same outcome another way"
        );
        let pending = json!({"status": "pending_approval"}).to_string();
        assert_eq!(
            run("write_file", json!({"path": "a.txt"}), &pending),
            "[write_file] `a.txt` awaiting the user's approval, not run"
        );
        assert_eq!(
            run("terminal", json!({"command": "ls"}), "BLOCKED: policy"),
            "[terminal] `ls` BLOCKED, not run"
        );
    }

    #[test]
    fn generic_stub_matches_upstream_and_skips_unorderable_calls() {
        assert_eq!(
            run("lookup", json!({"query": "q"}), &"x".repeat(1_200)),
            "[lookup] query=q (1,200 chars result)"
        );
        assert_eq!(
            run(
                "lookup",
                json!({"query": format!("{}\nsecond", "a".repeat(60))}),
                &"x".repeat(300)
            ),
            format!("[lookup] query={} (300 chars result)", "a".repeat(40))
        );
        assert_eq!(
            run(
                "lookup",
                json!({"q": "e"}),
                &json!({"error": "denied"}).to_string()
            ),
            format!(
                "[lookup] q=e ({} chars result) FAILED: denied",
                json!({"error": "denied"}).to_string().len()
            )
        );
        assert_eq!(
            summarize_tool_result("lookup", Some(&json!({"a": 1, "b": 2})), "x"),
            None
        );
        assert_eq!(
            summarize_tool_result("web_search", Some(&json!({})), "x"),
            None
        );
    }
}
