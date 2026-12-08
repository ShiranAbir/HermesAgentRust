//! `hermes hooks` — inspect and revoke shell-script hook approvals.
//!
//! Ports the read/revoke slice of upstream `hermes_cli/hooks.py`: parse the `hooks:` config block,
//! group configured hooks by event, show matcher/timeout and whether the `(event, command)` pair
//! is in `shell-hooks-allowlist.json`, revoke a command's approvals, check script presence, exec
//! bit and mtime drift, and fire hooks for synthetic event payloads. Other valid events, parsed
//! directives and outbound webhooks remain gaps.

use std::fs;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use hermes_config::document as doc;
use hermes_tools::profile_config::read_config;
use serde_json::{Value, json};

const ALLOWLIST: &str = "shell-hooks-allowlist.json";
const DEFAULT_TIMEOUT: u64 = 60;
const RESERVED: [&str; 2] = ["output_spill", "outbound"];

#[derive(Clone, Debug, PartialEq)]
struct Hook {
    event: String,
    command: String,
    matcher: Option<String>,
    timeout: u64,
}

fn hooks(config: &Value) -> Vec<Hook> {
    let Some(block) = doc::get_path(config, "hooks").ok().flatten() else {
        return Vec::new();
    };
    let Some(events) = block.as_object() else {
        return Vec::new();
    };
    let mut hooks = Vec::new();
    for (event, entries) in events {
        if RESERVED.contains(&event.as_str()) {
            continue;
        }
        let Some(entries) = entries.as_array() else {
            continue;
        };
        for entry in entries {
            let Some(entry) = entry.as_object() else {
                continue;
            };
            let command = entry
                .get("command")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|command| !command.is_empty());
            let Some(command) = command else {
                continue;
            };
            let matcher = entry
                .get("matcher")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|matcher| !matcher.is_empty())
                .map(str::to_owned);
            let timeout = entry
                .get("timeout")
                .and_then(Value::as_u64)
                .unwrap_or(DEFAULT_TIMEOUT);
            hooks.push(Hook {
                event: event.clone(),
                command: command.to_owned(),
                matcher,
                timeout,
            });
        }
    }
    hooks.sort_by(|left, right| {
        left.event
            .cmp(&right.event)
            .then(left.command.cmp(&right.command))
    });
    hooks
}

#[derive(Clone, Debug, PartialEq)]
struct Webhook {
    url: String,
    label: String,
    events: Vec<String>,
    signed: bool,
    matcher: Option<String>,
    timeout: u64,
}

fn webhooks(config: &Value) -> Vec<Webhook> {
    let Some(entries) = doc::get_path(config, "hooks.outbound")
        .ok()
        .flatten()
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| {
            let entry = entry.as_object()?;
            let url = entry.get("url").and_then(Value::as_str)?.trim();
            if url.is_empty() {
                return None;
            }
            let events = entry
                .get("events")
                .and_then(Value::as_array)
                .map(|events| {
                    events
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|event| !event.is_empty())
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if events.is_empty() {
                return None;
            }
            let name = entry
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty());
            let signed = ["secret", "secret_env"].iter().any(|key| {
                entry
                    .get(*key)
                    .and_then(Value::as_str)
                    .is_some_and(|value| !value.trim().is_empty())
            });
            let matcher = entry
                .get("matcher")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|matcher| !matcher.is_empty())
                .map(str::to_owned);
            let timeout = entry
                .get("timeout")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .clamp(1, 60);
            Some(Webhook {
                url: url.to_owned(),
                label: name.unwrap_or(url).to_owned(),
                events,
                signed,
                matcher,
                timeout,
            })
        })
        .collect()
}

fn allowlist(root: &Path) -> Vec<Value> {
    fs::read_to_string(root.join(ALLOWLIST))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.get("approvals").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

fn approval<'a>(approvals: &'a [Value], hook: &Hook) -> Option<&'a Value> {
    approvals.iter().find(|entry| {
        entry.get("event").and_then(Value::as_str) == Some(hook.event.as_str())
            && entry.get("command").and_then(Value::as_str) == Some(hook.command.as_str())
    })
}

/// List configured shell hooks and their consent state.
pub fn list(root: &Path) -> Result<()> {
    let source = read_config(root)?;
    let config = doc::merged_config(&source).context("parse profile config")?;
    let hooks = hooks(&config);
    let outbound = webhooks(&config);
    if hooks.is_empty() && outbound.is_empty() {
        println!("No shell hooks or outbound webhooks configured in config.yaml.");
        return Ok(());
    }
    if hooks.is_empty() {
        println!("No shell hooks configured in config.yaml.");
    }
    let approvals = allowlist(root);
    println!("Configured shell hooks ({} total):\n", hooks.len());
    let mut event = String::new();
    for hook in &hooks {
        if hook.event != event {
            event = hook.event.clone();
            println!("  [{event}]");
        }
        let matcher = hook
            .matcher
            .as_ref()
            .map(|matcher| format!(" matcher={matcher:?}"))
            .unwrap_or_default();
        let approval = approval(&approvals, hook);
        let status = if approval.is_some() {
            "✓ allowed"
        } else {
            "✗ not allowlisted"
        };
        println!(
            "    - {}{matcher} (timeout={}s, {status})",
            hook.command, hook.timeout
        );
        if let Some(approved_at) = approval
            .and_then(|entry| entry.get("approved_at"))
            .and_then(Value::as_str)
        {
            println!("      approved_at: {approved_at}");
        }
        if let Some(entry) = approval
            && let Some(path) = script_path(&hook.command)
            && let Some(drift) = mtime_drift(entry, &path)
        {
            println!("      ⚠ {drift} — run `hermes hooks doctor` to re-validate");
        }
    }
    if !outbound.is_empty() {
        println!("Configured outbound webhooks ({} total):\n", outbound.len());
        for target in &outbound {
            println!("  - {}", target.label);
            println!("      url:     {}", target.url);
            let matcher = target
                .matcher
                .as_ref()
                .map(|matcher| format!(" matcher={matcher:?}"))
                .unwrap_or_default();
            println!(
                "      events:  {}{matcher} (timeout={}s, {})",
                target.events.join(", "),
                target.timeout,
                if target.signed { "signed" } else { "UNSIGNED" }
            );
        }
    }
    println!();
    Ok(())
}

/// Remove every allowlist entry for one exact command string.
pub fn revoke(root: &Path, command: &str) -> Result<()> {
    let path = root.join(ALLOWLIST);
    let mut store = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_else(|| json!({"approvals": []}));
    let approvals = store
        .get_mut("approvals")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| anyhow::anyhow!("{ALLOWLIST} has no approvals array"))?;
    let before = approvals.len();
    approvals.retain(|entry| entry.get("command").and_then(Value::as_str) != Some(command));
    let removed = before - approvals.len();
    if removed == 0 {
        println!("No allowlist entries for '{command}'.");
        return Ok(());
    }
    let mut temporary = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer_pretty(&mut temporary, &store)?;
    temporary.as_file_mut().write_all(b"\n")?;
    temporary.persist(&path).context("write allowlist")?;
    println!(
        "Revoked {removed} allowlist entr{} for '{command}'.",
        if removed == 1 { "y" } else { "ies" }
    );
    Ok(())
}
fn script_path(command: &str) -> Option<std::path::PathBuf> {
    let tokens = command.split_whitespace().collect::<Vec<_>>();
    let first = tokens.first()?;
    let candidate = if matches!(
        first.rsplit(['/', '\\']).next().unwrap_or(first),
        "bash" | "sh" | "zsh" | "dash" | "fish"
    ) {
        tokens.get(1).copied().unwrap_or(first)
    } else {
        first
    };
    let expanded = if let Some(rest) = candidate.strip_prefix("~/") {
        std::env::var_os("HOME")
            .map(|home| std::path::Path::new(&home).join(rest))
            .unwrap_or_else(|| std::path::PathBuf::from(candidate))
    } else {
        std::path::PathBuf::from(candidate)
    };
    expanded.is_absolute().then_some(expanded)
}

fn script_mtime(path: &Path) -> Option<String> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    Some(
        chrono::DateTime::<chrono::Utc>::from(modified)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    )
}

fn mtime_drift(approval: &Value, path: &Path) -> Option<String> {
    let approved = approval
        .get("script_mtime_at_approval")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|stamp| !stamp.is_empty())?;
    let now = script_mtime(path)?;
    let approved_at = chrono::DateTime::parse_from_rfc3339(approved).ok()?;
    let now_at = chrono::DateTime::parse_from_rfc3339(&now).ok()?;
    (now_at > approved_at)
        .then(|| format!("script modified since approval (was {approved}, now {now})"))
}

fn script_is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .ok()
            .is_some_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Check each configured hook's script presence/exec bit, allowlist status, mtime drift and,
/// when allowlisted and runnable, a synthetic JSON smoke test.
pub async fn doctor(root: &Path) -> Result<bool> {
    let source = read_config(root)?;
    let config = doc::merged_config(&source).context("parse profile config")?;
    let hooks = hooks(&config);
    if hooks.is_empty() {
        println!("No shell hooks configured in config.yaml.");
        return Ok(true);
    }
    let approvals = allowlist(root);
    let mut ok = true;
    println!("Shell hook checks ({} total):", hooks.len());
    for hook in &hooks {
        let mut problems: Vec<String> = Vec::new();
        let executable = match script_path(&hook.command) {
            Some(path) if path.is_file() => {
                if !script_is_executable(&path) {
                    problems.push("not executable".to_owned());
                }
                script_is_executable(&path)
            }
            Some(path) => {
                problems.push(format!("script not found: {}", path.display()));
                false
            }
            None => false,
        };
        let entry = approval(&approvals, hook);
        match entry {
            None => problems.push("not allowlisted".to_owned()),
            Some(entry) => {
                if let Some(path) = script_path(&hook.command)
                    && let Some(drift) = mtime_drift(entry, &path)
                {
                    problems.push(drift);
                }
            }
        }
        if entry.is_some() && executable {
            let kwargs = default_kwargs(&hook.event);
            let payload = wire_payload(&hook.event, &kwargs, root);
            let result = run_once(hook, &payload).await;
            if result.timed_out {
                problems.push(format!("smoke test timed out after {:.3}s", result.elapsed));
            } else if let Some(error) = &result.error {
                problems.push(format!("smoke test error: {error}"));
            } else {
                let stdout = result.stdout.trim();
                if !stdout.is_empty() && serde_json::from_str::<Value>(stdout).is_err() {
                    problems.push(format!(
                        "smoke stdout was not valid JSON: {}",
                        truncate(stdout, 120)
                    ));
                }
            }
        }
        if problems.is_empty() {
            println!("  ✓ {} ({})", hook.command, hook.event);
        } else {
            ok = false;
            println!(
                "  ✗ {} ({}) — {}",
                hook.command,
                hook.event,
                problems.join(", ")
            );
        }
        if entry.is_none() {
            println!("    ℹ skipped JSON smoke test — not allowlisted yet");
        }
    }
    println!();
    Ok(ok)
}

const SUPPORTED_EVENTS: [&str; 17] = [
    "pre_tool_call",
    "post_tool_call",
    "pre_llm_call",
    "post_llm_call",
    "pre_verify",
    "on_session_start",
    "on_session_open",
    "on_session_end",
    "on_session_finalize",
    "on_session_reset",
    "on_session_delete",
    "pre_api_request",
    "post_api_request",
    "pre_auxiliary_call",
    "post_auxiliary_call",
    "post_curator_run",
    "subagent_stop",
];

fn default_kwargs(event: &str) -> Value {
    match event {
        "pre_tool_call" | "post_tool_call" => {
            let mut kwargs = json!({
                "tool_name": "terminal",
                "args": {"command": "echo hello"},
                "session_id": "test-session",
                "task_id": "test-task",
                "tool_call_id": "test-call",
            });
            if event == "post_tool_call" {
                kwargs["result"] = json!("{\"output\": \"hello\"}");
                kwargs["duration_ms"] = json!(42);
            }
            kwargs
        }
        "pre_llm_call" => json!({
            "session_id": "test-session",
            "user_message": "What is the weather?",
            "conversation_history": [],
            "is_first_turn": true,
            "model": "gpt-4",
            "platform": "cli",
        }),
        "post_llm_call" => json!({
            "session_id": "test-session",
            "model": "gpt-4",
            "platform": "cli",
        }),
        "pre_verify" => json!({
            "session_id": "test-session",
            "platform": "cli",
            "model": "gpt-4",
            "coding": true,
            "attempt": 0,
            "final_response": "All done — the change is applied.",
            "changed_paths": ["src/app.tsx"],
        }),
        "on_session_start" => json!({"session_id": "test-session"}),
        "on_session_open" => json!({
            "session_id": "test-session",
            "platform": "cli",
            "reason": "create",
        }),
        "on_session_end" => json!({
            "session_id": "test-session",
            "task_id": "test-task",
            "turn_id": "test-turn",
            "completed": true,
            "failed": false,
            "interrupted": false,
            "turn_exit_reason": "text_response(stop)",
            "model": "gpt-4",
            "platform": "cli",
        }),
        "on_session_finalize" | "on_session_reset" => json!({"session_id": "test-session"}),
        "on_session_delete" => json!({
            "session_id": "test-session",
            "reason": "delete",
            "profile": "default",
        }),
        "pre_api_request" => json!({
            "session_id": "test-session",
            "task_id": "test-task",
            "platform": "cli",
            "model": "claude-sonnet-4-6",
            "provider": "anthropic",
            "base_url": "https://api.anthropic.com",
            "api_mode": "anthropic_messages",
            "api_call_count": 1,
            "message_count": 4,
            "tool_count": 12,
            "approx_input_tokens": 2048,
            "request_char_count": 8192,
            "max_tokens": 4096,
        }),
        "post_api_request" => json!({
            "session_id": "test-session",
            "task_id": "test-task",
            "platform": "cli",
            "model": "claude-sonnet-4-6",
            "provider": "anthropic",
            "base_url": "https://api.anthropic.com",
            "api_mode": "anthropic_messages",
            "api_call_count": 1,
            "api_duration": 1.234,
            "finish_reason": "stop",
            "message_count": 4,
            "response_model": "claude-sonnet-4-6",
            "usage": {"input_tokens": 2048, "output_tokens": 512},
            "context_length": 200000,
            "assistant_content_chars": 1200,
            "assistant_tool_call_count": 0,
            "moa_references": null,
        }),
        "pre_auxiliary_call" => json!({
            "aux_task": "title_generation",
            "session_id": "test-session",
            "task_id": "test-task",
            "turn_id": "test-turn",
            "api_request_id": "aux-0123abcd",
            "platform": "cli",
            "model": "claude-haiku-4-5",
            "provider": "anthropic",
            "base_url": "https://api.anthropic.com",
            "api_mode": "anthropic_messages",
            "api_call_count": 1,
            "retry_count": 0,
            "streaming": false,
            "message_count": 2,
            "tool_count": 0,
            "approx_input_tokens": 256,
            "request_char_count": 1024,
            "max_tokens": 64,
        }),
        "post_auxiliary_call" => json!({
            "aux_task": "title_generation",
            "session_id": "test-session",
            "task_id": "test-task",
            "turn_id": "test-turn",
            "api_request_id": "aux-0123abcd",
            "platform": "cli",
            "model": "claude-haiku-4-5",
            "provider": "anthropic",
            "base_url": "https://api.anthropic.com",
            "api_mode": "anthropic_messages",
            "api_call_count": 1,
            "retry_count": 0,
            "streaming": false,
            "api_duration": 0.42,
            "finish_reason": "stop",
            "response_model": "claude-haiku-4-5",
            "usage": {"input_tokens": 256, "output_tokens": 12},
            "assistant_content_chars": 40,
            "assistant_tool_call_count": 0,
            "error": null,
            "error_type": null,
        }),
        "post_curator_run" => json!({
            "run_dir": "/home/user/.hermes/logs/curator/20260101-000000",
            "run_json_path": "/home/user/.hermes/logs/curator/20260101-000000/run.json",
            "report_md_path": "/home/user/.hermes/logs/curator/20260101-000000/REPORT.md",
            "dry_run": false,
        }),
        "subagent_stop" => json!({
            "parent_session_id": "parent-sess",
            "child_role": null,
            "child_summary": "Synthetic summary for hooks test",
            "child_status": "completed",
            "tool_call_history": [{
                "tool_name": "write_file",
                "tool_input": {
                    "argument_keys": ["content", "path"],
                    "targets": {"path": "notes/report.txt"}
                },
                "input_bytes": 128,
                "output_bytes": 32,
                "status": "ok",
            }],
            "duration_ms": 1234,
        }),
        _ => json!({"session_id": "test-session"}),
    }
}

fn wire_payload(event: &str, kwargs: &Value, root: &Path) -> Value {
    let mut extra = kwargs.as_object().cloned().unwrap_or_default();
    for key in ["tool_name", "args", "session_id", "parent_session_id"] {
        extra.remove(key);
    }
    extra.insert("kanban_task_id".to_owned(), Value::Null);
    let tool_name = kwargs.get("tool_name").cloned().unwrap_or(Value::Null);
    let tool_input = kwargs
        .get("args")
        .filter(|args| args.is_object())
        .cloned()
        .unwrap_or(Value::Null);
    let session_id = kwargs
        .get("session_id")
        .or_else(|| kwargs.get("parent_session_id"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    json!({
        "hook_event_name": event,
        "tool_name": tool_name,
        "tool_input": tool_input,
        "session_id": session_id,
        "cwd": std::env::current_dir().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default(),
        "profile": crate::dump_cmd::profile_name(root),
        "extra": extra,
    })
}

fn matcher_matches(hook: &Hook, tool: Option<&str>) -> bool {
    let Some(matcher) = &hook.matcher else {
        return true;
    };
    let Some(tool) = tool else {
        return false;
    };
    regex::Regex::new(&format!("^(?:{matcher})$"))
        .map_or(tool == matcher, |regex| regex.is_match(tool))
}

struct HookRun {
    returncode: Option<i32>,
    stdout: String,
    stderr: String,
    timed_out: bool,
    elapsed: f64,
    error: Option<String>,
}

async fn run_once(hook: &Hook, payload: &Value) -> HookRun {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;

    let mut parts = hook.command.split_whitespace();
    let Some(program) = parts.next() else {
        return HookRun {
            returncode: None,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: false,
            elapsed: 0.0,
            error: Some("empty command".to_owned()),
        };
    };
    let mut command = tokio::process::Command::new(program);
    command
        .args(parts)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return HookRun {
                returncode: None,
                stdout: String::new(),
                stderr: String::new(),
                timed_out: false,
                elapsed: 0.0,
                error: Some(error.to_string()),
            };
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let text = payload.to_string();
        let _ = stdin.write_all(text.as_bytes()).await;
    }
    let started = std::time::Instant::now();
    match tokio::time::timeout(
        std::time::Duration::from_secs(hook.timeout),
        child.wait_with_output(),
    )
    .await
    {
        Ok(Ok(output)) => HookRun {
            returncode: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            timed_out: false,
            elapsed: started.elapsed().as_secs_f64(),
            error: None,
        },
        Ok(Err(error)) => HookRun {
            returncode: None,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: false,
            elapsed: started.elapsed().as_secs_f64(),
            error: Some(error.to_string()),
        },
        Err(_) => HookRun {
            returncode: None,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: true,
            elapsed: started.elapsed().as_secs_f64(),
            error: None,
        },
    }
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        text.to_owned()
    } else {
        format!("{}...", text.chars().take(limit - 3).collect::<String>())
    }
}

/// Fire the configured hooks for one event with a synthetic payload.
pub async fn test(
    root: &Path,
    event: &str,
    for_tool: Option<&str>,
    payload_file: Option<&Path>,
) -> Result<()> {
    if !SUPPORTED_EVENTS.contains(&event) {
        println!("Unknown event: {event:?}");
        println!("Supported events: {}", SUPPORTED_EVENTS.join(", "));
        return Ok(());
    }
    let source = read_config(root)?;
    let config = doc::merged_config(&source).context("parse profile config")?;
    let mut kwargs = default_kwargs(event);
    if let Some(tool) = for_tool {
        kwargs["tool_name"] = json!(tool);
    }
    if let Some(path) = payload_file {
        let text = fs::read_to_string(path)
            .with_context(|| format!("read payload file {}", path.display()))?;
        let custom: Value = serde_json::from_str(&text)
            .with_context(|| format!("parse payload file {}", path.display()))?;
        if let Some(custom) = custom.as_object() {
            if let Some(object) = kwargs.as_object_mut() {
                for (key, value) in custom {
                    object.insert(key.clone(), value.clone());
                }
            }
        } else {
            println!("Warning: {} is not a JSON object; ignoring", path.display());
        }
    }
    let mut specs = hooks(&config)
        .into_iter()
        .filter(|hook| hook.event == event)
        .collect::<Vec<_>>();
    if let Some(tool) = for_tool {
        specs.retain(|hook| {
            !matches!(event, "pre_tool_call" | "post_tool_call")
                || matcher_matches(hook, Some(tool))
        });
    }
    if specs.is_empty() {
        println!("No shell hooks configured for event: {event}");
        if for_tool.is_some() {
            println!(
                "(with matcher filter --for-tool={})",
                for_tool.unwrap_or_default()
            );
        }
        return Ok(());
    }
    let payload = wire_payload(event, &kwargs, root);
    println!("Firing {} hook(s) for event '{event}':\n", specs.len());
    for hook in specs {
        println!("  → {}", hook.command);
        let result = run_once(&hook, &payload).await;
        if let Some(error) = &result.error {
            println!("      ✗ error: {error}");
        } else if result.timed_out {
            println!("      ✗ timed out after {:.3}s", result.elapsed);
        } else {
            println!(
                "      exit={}  elapsed={:.3}s",
                result
                    .returncode
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "?".to_owned()),
                result.elapsed
            );
            for (stream, text) in [("stdout", &result.stdout), ("stderr", &result.stderr)] {
                let text = text.trim();
                if !text.is_empty() {
                    println!("      {stream}: {}", truncate(text, 400));
                }
            }
            let parsed = result
                .stdout
                .trim()
                .parse::<Value>()
                .ok()
                .filter(|value| value.is_object());
            println!(
                "      parsed: {}",
                parsed.map(|value| value.to_string()).unwrap_or_else(|| {
                    "<none — hook contributed nothing to the dispatcher>".to_owned()
                })
            );
        }
        println!();
    }
    Ok(())
}
