use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};
use tempfile::TempDir;

fn cli(state: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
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

fn seed(state: &Path) -> PathBuf {
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("config.yaml"), "{}\n").unwrap();
    profile
}

fn auth(profile: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(profile.join("auth.json")).unwrap()).unwrap()
}

#[test]
fn add_creates_auth_json_and_stores_the_api_key_entry() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);

    let output = cli(
        &state,
        &[
            "auth",
            "add",
            "deepseek",
            "--type",
            "api-key",
            "--api-key",
            "sk-test-secret",
            "--label",
            "prod",
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(
        text.contains("Added deepseek credential #1: \"prod\""),
        "{text}"
    );
    assert!(!text.contains("sk-test-secret"), "{text}");

    let stored = auth(&profile);
    let entry = &stored["credential_pool"]["deepseek"][0];
    assert_eq!(entry["provider"], "deepseek");
    assert_eq!(entry["label"], "prod");
    assert_eq!(entry["auth_type"], "api_key");
    assert_eq!(entry["priority"], 0);
    assert_eq!(entry["source"], "manual");
    assert_eq!(entry["access_token"], "sk-test-secret");
    assert_eq!(entry["base_url"], "https://api.deepseek.com/v1");
    assert_eq!(entry["id"].as_str().unwrap().len(), 6);

    let listed = stdout(&cli(&state, &["auth", "list", "--provider", "deepseek"]));
    assert!(listed.contains("prod"), "{listed}");
    assert!(!listed.contains("sk-test-secret"), "{listed}");
}

#[test]
fn add_canonicalizes_aliases_and_defaults_the_label() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);

    let output = cli(
        &state,
        &["auth", "add", "deep-seek", "--api-key", "key-one"],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("Added deepseek credential #1: \"api-key-1\""));

    let second = cli(&state, &["auth", "add", "deepseek", "--api-key", "key-two"]);
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(stdout(&second).contains("Added deepseek credential #2: \"api-key-2\""));

    let stored = auth(&profile);
    assert!(stored["credential_pool"].get("deep-seek").is_none());
    assert_eq!(
        stored["credential_pool"]["deepseek"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn add_with_priority_reorders_the_pool() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    std::fs::write(
        profile.join("auth.json"),
        serde_json::to_vec_pretty(&json!({
            "credential_pool": {
                "openrouter": [
                    {"id": "e1", "label": "first", "priority": 0, "access_token": "a"},
                    {"id": "e2", "label": "second", "priority": 1, "access_token": "b"},
                    {"id": "e3", "label": "third", "priority": 2, "access_token": "c"}
                ]
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let output = cli(
        &state,
        &[
            "auth",
            "add",
            "openrouter",
            "--api-key",
            "new-key",
            "--priority",
            "0",
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert!(
        text.contains("Added openrouter credential #4: \"api-key-4\""),
        "{text}"
    );
    assert!(
        text.contains("Set openrouter credential \"api-key-4\" to priority 0 (#1 in `hermes auth list openrouter`)"),
        "{text}"
    );

    let stored = auth(&profile);
    let pool = stored["credential_pool"]["openrouter"].as_array().unwrap();
    assert_eq!(pool.len(), 4);
    assert_eq!(pool[0]["label"], "api-key-4");
    assert_eq!(pool[0]["priority"], 0);
    assert_eq!(pool[1]["label"], "first");
    assert_eq!(pool[2]["label"], "second");
    assert_eq!(pool[3]["label"], "third");
    for (index, entry) in pool.iter().enumerate() {
        assert_eq!(entry["priority"], index);
    }
}

#[test]
fn add_rejects_oauth_missing_keys_and_unknown_providers() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(&state);

    let oauth = cli(&state, &["auth", "add", "anthropic", "--type", "oauth"]);
    assert!(!oauth.status.success());
    assert!(stderr(&oauth).contains("--type oauth` is not ported"));

    let missing = cli(&state, &["auth", "add", "deepseek"]);
    assert!(!missing.status.success());
    assert!(stderr(&missing).contains("no API key provided"));

    let unknown = cli(&state, &["auth", "add", "not-a-provider", "--api-key", "k"]);
    assert!(!unknown.status.success());
    assert!(stderr(&unknown).contains("unknown provider 'not-a-provider'"));

    let bad_type = cli(
        &state,
        &[
            "auth",
            "add",
            "deepseek",
            "--type",
            "magic",
            "--api-key",
            "k",
        ],
    );
    assert!(!bad_type.status.success());
    assert!(stderr(&bad_type).contains("unsupported auth type 'magic'"));
}
