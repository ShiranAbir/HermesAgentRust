#![forbid(unsafe_code)]

//! Interactive `chat` offers the skills toolset by default (`platform_toolsets.cli`).

use std::process::Command;

use serde_json::{Value, json};
use tempfile::TempDir;

const SKILL: &str =
    "---\nname: demo\ndescription: Use when demoing. Shows things.\n---\n# Demo\nStep one.\n";

fn run(config: Option<&str>, replies: Value, extra: &[&str]) -> (TempDir, Vec<Value>) {
    let dir = TempDir::new().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir(&state).unwrap();
    std::fs::create_dir(dir.path().join("home")).unwrap();
    if let Some(config) = config {
        std::fs::write(state.join("config.yaml"), config).unwrap();
    }
    let path = dir.path().join("replies.json");
    std::fs::write(&path, replies.to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_hermes"))
        .env("HOME", dir.path().join("home"))
        .arg("--state-dir")
        .arg(&state)
        .args(["chat", "-q", "go", "--fixture"])
        .arg(&path)
        .args(extra)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let session = String::from_utf8_lossy(&output.stderr)
        .lines()
        .find_map(|line| line.strip_prefix("Session ").map(str::to_owned))
        .unwrap();
    let transcript = Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(&state)
        .args(["transcript", &session])
        .output()
        .unwrap();
    let messages = serde_json::from_slice(&transcript.stdout).unwrap();
    (dir, messages)
}

fn tool_replies() -> Value {
    json!([
        {"reply":{"type":"tool_calls","calls":[
            {"id":"c1","name":"skill_manage","arguments":{"action":"create","name":"demo","content":SKILL}}
        ]}},
        {"reply":{"type":"tool_calls","calls":[
            {"id":"c2","name":"skills_list","arguments":{}}
        ]}},
        {"reply":{"type":"text","chunks":["done"]}}
    ])
}

fn tool_results(messages: &[Value]) -> Vec<String> {
    messages
        .iter()
        .filter(|message| message["role"] == "tool")
        .map(|message| message["content"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn chat_offers_skills_tools_by_default() {
    let (dir, messages) = run(None, tool_replies(), &[]);
    let results = tool_results(&messages);
    assert_eq!(results.len(), 2, "{messages:?}");
    assert!(results[1].contains("demo"), "{}", results[1]);
    assert!(dir.path().join("state/skills/demo/SKILL.md").exists());
}

#[test]
fn platform_toolsets_can_turn_skills_off() {
    let (dir, _) = run(
        Some("platform_toolsets:\n  cli: [todo]\n"),
        tool_replies(),
        &[],
    );
    assert!(!dir.path().join("state/skills/demo/SKILL.md").exists());
}

#[test]
fn explicit_toolset_flag_replaces_the_default() {
    let (dir, _) = run(None, tool_replies(), &["--toolset", "todo"]);
    assert!(!dir.path().join("state/skills/demo/SKILL.md").exists());
}
