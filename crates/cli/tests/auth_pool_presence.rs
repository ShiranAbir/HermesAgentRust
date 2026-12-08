use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::json;
use tempfile::TempDir;

fn cli(state: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .env_clear()
        .arg("--state-dir")
        .arg(state)
        .arg("--profile")
        .arg("coder")
        .args(arguments)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn seed(state: &Path, pool: serde_json::Value) -> PathBuf {
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(&profile).unwrap();
    let latest = hermes_config::document::defaults()
        .get("_config_version")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(1);
    std::fs::write(
        profile.join("config.yaml"),
        format!("_config_version: {latest}\n"),
    )
    .unwrap();
    std::fs::write(
        profile.join("auth.json"),
        serde_json::to_vec_pretty(&json!({"credential_pool": pool})).unwrap(),
    )
    .unwrap();
    profile
}

fn pool() -> serde_json::Value {
    json!({
        "openrouter": [
            {"id": "o1", "label": "main", "access_token": "sk-or-secret"},
            {"id": "o2", "label": "empty", "access_token": "  "}
        ],
        "nous": [
            {"id": "n1", "label": "oauth", "agent_key": "nous-secret"}
        ],
        "deepseek": [
            {"id": "d1", "label": "none"}
        ]
    })
}

#[test]
fn dump_reports_auth_pool_keys_without_secrets() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(&state, pool());

    let output = cli(&state, &["dump"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(
        text.contains("openrouter           set (auth pool)"),
        "{text}"
    );
    assert!(
        text.contains("nous                 set (auth pool)"),
        "{text}"
    );
    assert!(text.contains("deepseek             not set"), "{text}");
    assert!(!text.contains("sk-or-secret"), "{text}");
    assert!(!text.contains("nous-secret"), "{text}");

    let masked = stdout(&cli(&state, &["dump", "--show-keys"]));
    assert!(
        masked.contains("openrouter           set (auth pool)"),
        "{masked}"
    );
    assert!(!masked.contains("sk-or-secret"), "{masked}");
}

#[test]
fn status_and_doctor_count_auth_pool_providers() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(&state, pool());

    let status = cli(&state, &["status", "--full"]);
    assert!(status.status.success(), "{}", stderr(&status));
    let text = stdout(&status);
    assert!(text.contains("openrouter, nous"), "{text}");
    assert!(text.contains("openrouter:   configured"), "{text}");
    assert!(text.contains("nous:         configured"), "{text}");
    assert!(text.contains("deepseek:     not configured"), "{text}");

    let doctor = cli(&state, &["doctor"]);
    assert!(doctor.status.success(), "{}", stderr(&doctor));
    assert!(stdout(&doctor).contains("2 provider key(s) configured"));
}

#[test]
fn missing_or_unreadable_auth_json_falls_back_to_env_only() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state, json!({}));
    let text = stdout(&cli(&state, &["dump"]));
    assert!(text.contains("openrouter           not set"), "{text}");

    std::fs::write(profile.join("auth.json"), "not json").unwrap();
    let text = stdout(&cli(&state, &["dump"]));
    assert!(text.contains("openrouter           not set"), "{text}");
    assert!(text.contains("nous                 not set"), "{text}");
}
