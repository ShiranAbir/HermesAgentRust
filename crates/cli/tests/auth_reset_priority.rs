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
    std::fs::write(
        profile.join("auth.json"),
        serde_json::to_vec_pretty(&json!({
            "credential_pool": {
                "openrouter": [
                    {
                        "id": "e1",
                        "label": "primary",
                        "priority": 0,
                        "last_status": "exhausted",
                        "last_status_at": 123,
                        "last_error_code": 429,
                        "model_cooldowns": {"model-a": 60},
                        "extra": {"failure_reason": "quota"}
                    },
                    {
                        "id": "e2",
                        "label": "secondary",
                        "priority": 1,
                        "last_status": "ok",
                        "last_status_at": 456
                    },
                    {"id": "e3", "label": "third", "priority": 2}
                ],
                "anthropic": [
                    {"id": "a1", "label": "shared", "priority": 0},
                    {"id": "a2", "label": "shared", "priority": 1}
                ]
            }
        }))
        .unwrap(),
    )
    .unwrap();
    profile
}

fn auth(profile: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(profile.join("auth.json")).unwrap()).unwrap()
}

#[test]
fn reset_all_clears_every_stale_entry() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);

    let output = cli(&state, &["auth", "reset", "openrouter"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("Reset status on 2 openrouter credentials"));

    let stored = auth(&profile);
    let pool = stored["credential_pool"]["openrouter"].as_array().unwrap();
    for entry in &pool[..2] {
        assert_eq!(entry["last_status"], Value::Null);
        assert_eq!(entry["last_status_at"], Value::Null);
        assert_eq!(entry["last_error_code"], Value::Null);
        assert!(entry["status_cleared_at"].as_f64().unwrap() > 0.0);
    }
    assert_eq!(pool[0]["model_cooldowns"], Value::Null);
    assert_eq!(pool[0]["extra"]["failure_reason"], Value::Null);
    assert_eq!(pool[2]["last_status"], Value::Null);
    assert!(pool[2].get("status_cleared_at").is_none());
}

#[test]
fn reset_one_target_by_index_id_and_label() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);

    let by_index = cli(&state, &["auth", "reset", "openrouter", "1"]);
    assert!(by_index.status.success(), "{}", stderr(&by_index));
    assert!(stdout(&by_index).contains("Reset status on openrouter credential #1 (primary)"));

    let by_id = cli(&state, &["auth", "reset", "openrouter", "e2"]);
    assert!(by_id.status.success(), "{}", stderr(&by_id));
    assert!(stdout(&by_id).contains("credential #2 (secondary)"));

    let by_label = cli(&state, &["auth", "reset", "openrouter", "THIRD"]);
    assert!(by_label.status.success(), "{}", stderr(&by_label));
    assert!(stdout(&by_label).contains("credential #3 (third)"));

    let stored = auth(&profile);
    assert_eq!(
        stored["credential_pool"]["openrouter"][0]["last_status"],
        Value::Null
    );
    assert_eq!(
        stored["credential_pool"]["openrouter"][1]["last_status"],
        Value::Null
    );

    let out_of_range = cli(&state, &["auth", "reset", "openrouter", "9"]);
    assert!(!out_of_range.status.success());
    assert!(stderr(&out_of_range).contains("no credential #9"));

    let ambiguous = cli(&state, &["auth", "reset", "anthropic", "shared"]);
    assert!(!ambiguous.status.success());
    assert!(stderr(&ambiguous).contains("ambiguous"));

    let missing_pool = cli(&state, &["auth", "reset", "nous"]);
    assert!(!missing_pool.status.success());
    assert!(stderr(&missing_pool).contains("no credential pool for 'nous'"));
}

#[test]
fn priority_reorders_and_renumbers_the_pool() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);

    let output = cli(&state, &["auth", "priority", "openrouter", "third", "0"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains(
        "Set openrouter credential \"third\" to priority 0 (#1 in `hermes auth list openrouter`)"
    ));

    let stored = auth(&profile);
    let pool = stored["credential_pool"]["openrouter"].as_array().unwrap();
    assert_eq!(pool[0]["id"], "e3");
    assert_eq!(pool[1]["id"], "e1");
    assert_eq!(pool[2]["id"], "e2");
    assert_eq!(pool[0]["priority"], 0);
    assert_eq!(pool[1]["priority"], 1);
    assert_eq!(pool[2]["priority"], 2);

    let by_index = cli(&state, &["auth", "priority", "openrouter", "2", "0"]);
    assert!(by_index.status.success(), "{}", stderr(&by_index));
    let pool = auth(&profile)["credential_pool"]["openrouter"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(pool[0]["id"], "e1");
    assert_eq!(pool[1]["id"], "e3");
    assert_eq!(pool[2]["id"], "e2");
}

#[test]
fn priority_clamps_and_rejects_bad_targets() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);

    let clamped = cli(&state, &["auth", "priority", "openrouter", "primary", "99"]);
    assert!(clamped.status.success(), "{}", stderr(&clamped));
    assert!(stdout(&clamped).contains(
        "Set openrouter credential \"primary\" to priority 2 (#3 in `hermes auth list openrouter`)"
    ));
    assert!(stderr(&clamped).contains("requested priority 99"));
    assert!(stderr(&clamped).contains("clamped"));
    assert_eq!(
        auth(&profile)["credential_pool"]["openrouter"]
            .as_array()
            .unwrap()[2]["id"],
        "e1"
    );

    let negative = cli(
        &state,
        &["auth", "priority", "openrouter", "secondary", "-5"],
    );
    assert!(negative.status.success(), "{}", stderr(&negative));
    assert!(stderr(&negative).contains("requested priority -5"));
    assert_eq!(
        auth(&profile)["credential_pool"]["openrouter"]
            .as_array()
            .unwrap()[0]["id"],
        "e2"
    );

    let missing = cli(&state, &["auth", "priority", "openrouter", "nope", "0"]);
    assert!(!missing.status.success());
    assert!(stderr(&missing).contains("no credential matching 'nope'"));

    let empty = cli(&state, &["auth", "priority", "nous", "x", "0"]);
    assert!(!empty.status.success());
    assert!(stderr(&empty).contains("no credential pool for 'nous'"));
}
