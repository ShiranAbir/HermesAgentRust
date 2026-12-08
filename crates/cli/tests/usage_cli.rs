use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use rusqlite::{Connection, params};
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

fn seed(state: &Path) -> PathBuf {
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("config.yaml"), "{}\n").unwrap();
    profile
}

fn database(profile: &Path) {
    let connection = Connection::open(profile.join("sessions.sqlite3")).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE session_metadata (
                session_id TEXT PRIMARY KEY, api_call_count INTEGER, input_tokens INTEGER,
                output_tokens INTEGER, cache_read_tokens INTEGER, cache_write_tokens INTEGER,
                reasoning_tokens INTEGER, estimated_cost_usd REAL
             );
             CREATE TABLE session_model_usage (
                session_id TEXT NOT NULL, model TEXT NOT NULL, billing_provider TEXT NOT NULL DEFAULT '',
                billing_base_url TEXT NOT NULL DEFAULT '', billing_mode TEXT NOT NULL DEFAULT '',
                task TEXT NOT NULL DEFAULT '', api_call_count INTEGER NOT NULL DEFAULT 0,
                input_tokens INTEGER NOT NULL DEFAULT 0, output_tokens INTEGER NOT NULL DEFAULT 0,
                cache_read_tokens INTEGER NOT NULL DEFAULT 0, cache_write_tokens INTEGER NOT NULL DEFAULT 0,
                reasoning_tokens INTEGER NOT NULL DEFAULT 0, estimated_cost_usd REAL NOT NULL DEFAULT 0,
                actual_cost_usd REAL NOT NULL DEFAULT 0, cost_status TEXT, cost_source TEXT,
                first_seen REAL, last_seen REAL,
                PRIMARY KEY (session_id, model, billing_provider, billing_base_url, billing_mode, task)
             );",
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO session_metadata(session_id, api_call_count, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, reasoning_tokens, estimated_cost_usd) VALUES('one', 3, 1000, 500, 200, 100, 50, 0.12)",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO session_model_usage(session_id, model, billing_provider, api_call_count, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, reasoning_tokens, estimated_cost_usd) VALUES('one', 'gpt-5', 'openai', 3, 1000, 500, 200, 100, 50, 0.12)",
            params![],
        )
        .unwrap();
}

#[test]
fn usage_reports_totals_and_models() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    database(&profile);

    let output = cli(&state, &["usage", "--local"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = stdout(&output);
    assert!(text.contains("Sessions:        1"), "{text}");
    assert!(text.contains("API calls:       3"), "{text}");
    assert!(
        text.contains("input=1000 output=500 cache_read=200 cache_write=100 reasoning=50"),
        "{text}"
    );
    assert!(text.contains("Estimated cost:  $0.1200"), "{text}");
    assert!(text.contains("gpt-5 (openai)  calls=3"), "{text}");
    assert!(text.contains("cost=$0.1200"), "{text}");
}

#[test]
fn usage_json_and_empty_store() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    database(&profile);

    let output = cli(&state, &["usage", "--local", "--json"]);
    assert!(output.status.success());
    let data: serde_json::Value = serde_json::from_str(stdout(&output).trim()).unwrap();
    assert_eq!(data["sessions"], 1);
    assert_eq!(data["input_tokens"], 1000);
    assert_eq!(data["models"][0]["model"], "gpt-5");
    assert_eq!(data["models"][0]["provider"], "openai");

    let empty_state = temporary.path().join("empty");
    let empty_profile = seed(&empty_state);
    let empty = cli(&empty_state, &["usage", "--local"]);
    assert!(empty.status.success());
    let text = stdout(&empty);
    assert!(text.contains("Sessions:        0"), "{text}");
    assert!(text.contains("No per-model usage recorded."), "{text}");
    assert!(!empty_profile.join("sessions.sqlite3").exists());
}
