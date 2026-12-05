//! `hermes.tool.progress` SSE payloads, matching the pinned `_on_tool_start` and
//! `_on_tool_complete` in `api_server_openai_routes.py`.

use serde_json::{Value, json};

pub(super) fn running(id: &str, name: &str, arguments: &Value) -> Value {
    json!({
        "tool": name,
        "emoji": emoji(name),
        "label": preview(name, arguments).unwrap_or_else(|| name.to_owned()),
        "toolCallId": id,
        "status": "running",
    })
}

pub(super) fn completed(id: &str, name: &str) -> Value {
    json!({"tool": name, "toolCallId": id, "status": "completed"})
}

/// Registry emoji for the implemented tools; `get_tool_emoji` defaults to a bolt.
fn emoji(name: &str) -> &'static str {
    match name {
        "read_file" => "\u{1f4d6}",
        "write_file" => "\u{270d}\u{fe0f}",
        "patch" => "\u{1f527}",
        "search_files" => "\u{1f50e}",
        "todo_list" => "\u{1f4cb}",
        _ => "\u{26a1}",
    }
}

fn oneline(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `build_tool_preview` with the unlimited default preview length.
pub(super) fn preview(name: &str, arguments: &Value) -> Option<String> {
    let arguments = arguments.as_object().filter(|map| !map.is_empty())?;
    match name {
        "read_file" => {
            let path = ["path", "file", "filepath"]
                .iter()
                .find_map(|key| arguments.get(*key).filter(|value| !is_falsy(value)))?;
            let path = python_str(path);
            let normalized = path.replace('\\', "/");
            let base = normalized
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .filter(|part| !part.is_empty() && *part != ".")
                .unwrap_or(&path);
            let line = match arguments.get("offset").and_then(Value::as_i64) {
                Some(offset) if offset > 0 => {
                    match arguments.get("limit").and_then(Value::as_i64) {
                        Some(limit) if limit > 1 => format!("L{offset}-{}", offset + limit - 1),
                        _ => format!("L{offset}"),
                    }
                }
                _ => String::new(),
            };
            Some(format!("{base} {line}").trim().to_owned()).filter(|label| !label.is_empty())
        }
        "todo_list" => Some(match arguments.get("todos") {
            None | Some(Value::Null) => "reading task list".to_owned(),
            Some(todos) => {
                let verb = if arguments.get("merge").is_some_and(|merge| !is_falsy(merge)) {
                    "updating"
                } else {
                    "planning"
                };
                let count = match todos {
                    Value::Array(items) => items.len(),
                    Value::Object(map) => map.len(),
                    Value::String(text) => text.chars().count(),
                    _ => 0,
                };
                format!("{verb} {count} task(s)")
            }
        }),
        _ => {
            let key = match name {
                "write_file" | "patch" => "path",
                "search_files" => "pattern",
                _ => [
                    "query", "text", "command", "path", "name", "prompt", "code", "goal",
                ]
                .into_iter()
                .find(|key| arguments.contains_key(*key))?,
            };
            let value = arguments.get(key)?;
            let value = match value {
                Value::Array(items) => items.first().map(python_str).unwrap_or_default(),
                other => python_str(other),
            };
            Some(oneline(&value)).filter(|label| !label.is_empty())
        }
    }
}

fn is_falsy(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(flag) => !flag,
        Value::Number(number) => number.as_f64() == Some(0.0),
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(map) => map.is_empty(),
    }
}

fn python_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(true) => "True".to_owned(),
        Value::Bool(false) => "False".to_owned(),
        Value::Null => "None".to_owned(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{completed, running};

    #[test]
    fn labels_follow_the_pinned_previews() {
        let label = |name: &str, args| running("c", name, &args)["label"].clone();
        assert_eq!(label("read_file", json!({"path": "dir/a.txt"})), "a.txt");
        assert_eq!(
            label(
                "read_file",
                json!({"path": "a.txt", "offset": 3, "limit": 5})
            ),
            "a.txt L3-7"
        );
        assert_eq!(
            label("search_files", json!({"pattern": "a  b\nc"})),
            "a b c"
        );
        assert_eq!(label("write_file", json!({"path": "n.txt"})), "n.txt");
        assert_eq!(label("todo_list", json!({})), "todo_list");
        assert_eq!(
            label("todo_list", json!({"todos": null})),
            "reading task list"
        );
        assert_eq!(
            label("todo_list", json!({"todos": [{}], "merge": true})),
            "updating 1 task(s)"
        );
        assert_eq!(completed("c", "patch")["status"], "completed");
    }
}
