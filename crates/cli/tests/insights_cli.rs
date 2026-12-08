use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use hermes_contracts::{Message, SessionId, ToolCall};
use hermes_runtime::Session;
use hermes_sqlite::SqliteSession;
use rusqlite::{Connection, params};
use serde_json::json;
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

async fn session(profile: &Path, id: &str, messages: usize, source: &str, ended: f64) {
    let id: SessionId = id.parse().unwrap();
    let mut session = SqliteSession::open(profile.to_owned(), id.clone(), false)
        .await
        .unwrap();
    session
        .append(
            &(0..messages)
                .map(|index| Message::User {
                    content: format!("message {index}"),
                })
                .collect::<Vec<_>>(),
        )
        .await
        .unwrap();
    let connection = Connection::open(profile.join("sessions.sqlite3")).unwrap();
    connection
        .execute(
            "UPDATE session_metadata SET source = ?1, started_at = ?2, ended_at = ?2 WHERE session_id = ?3",
            params![source, ended, id.as_str()],
        )
        .unwrap();
}

#[allow(clippy::too_many_arguments)]
fn usage(
    profile: &Path,
    session_id: &str,
    model: &str,
    input: i64,
    output: i64,
    estimated: f64,
    calls: i64,
    last_seen: f64,
) {
    let connection = Connection::open(profile.join("sessions.sqlite3")).unwrap();
    connection
        .execute(
            "INSERT INTO session_model_usage(session_id, model, input_tokens, output_tokens, \
             cache_read_tokens, cache_write_tokens, reasoning_tokens, estimated_cost_usd, \
             actual_cost_usd, api_call_count, first_seen, last_seen) \
             VALUES(?1, ?2, ?3, ?4, 0, 0, 0, ?5, 0, ?6, ?7, ?7)",
            params![
                session_id, model, input, output, estimated, calls, last_seen
            ],
        )
        .unwrap();
}

#[tokio::test]
async fn reports_overview_models_platforms_and_top_sessions() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    session(&profile, "session-a", 1, "cli", now - 100.0).await;
    session(&profile, "session-b", 2, "telegram", now - 200.0).await;
    usage(
        &profile,
        "session-a",
        "deepseek-chat",
        700,
        300,
        0.5,
        2,
        now - 100.0,
    );
    usage(
        &profile,
        "session-b",
        "openrouter/gpt-5",
        400,
        100,
        0.001,
        1,
        now - 200.0,
    );

    let output = cli(&state, &["insights"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = stdout(&output);
    assert!(text.contains("Hermes Insights (last 30 days)"), "{text}");
    assert!(text.contains("Sessions:       2"), "{text}");
    assert!(text.contains("Messages:       3"), "{text}");
    assert!(text.contains("Tokens:         1500"), "{text}");
    assert!(text.contains("Estimated cost: $0.50"), "{text}");
    assert!(text.contains("deepseek-chat"), "{text}");
    assert!(text.contains("1000 tokens  $0.50"), "{text}");
    assert!(text.contains("openrouter/gpt-5"), "{text}");
    assert!(text.contains("500 tokens  $0.0010"), "{text}");
    assert!(text.contains("cli              1 session(s)"), "{text}");
    assert!(text.contains("telegram         1 session(s)"), "{text}");
    assert!(text.contains("session-a"), "{text}");
    assert!(text.contains("session-b"), "{text}");

    let filtered = stdout(&cli(&state, &["insights", "--source", "telegram"]));
    assert!(filtered.contains("Sessions:       1"), "{filtered}");
    assert!(filtered.contains("Messages:       2"), "{filtered}");
    assert!(filtered.contains("Tokens:         500"), "{filtered}");
    assert!(filtered.contains("openrouter/gpt-5"), "{filtered}");
    assert!(!filtered.contains("deepseek-chat"), "{filtered}");
    assert!(!filtered.contains("session-a"), "{filtered}");
}

#[test]
fn empty_or_missing_stores_report_no_data() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(&state);
    let output = cli(&state, &["insights"]);
    assert!(output.status.success());
    assert_eq!(
        stdout(&output),
        "Hermes Insights (last 30 days)\n\nNo session data found for the last 30 days.\n"
    );
    assert!(!state.join("profiles/coder/sessions.sqlite3").exists());
}

#[tokio::test]
async fn days_filter_excludes_older_usage() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    session(&profile, "recent", 1, "cli", now - 100.0).await;
    usage(
        &profile,
        "recent",
        "deepseek-chat",
        10,
        5,
        0.01,
        1,
        now - 100.0,
    );
    session(&profile, "old", 1, "cli", now - 40.0 * 86_400.0).await;
    usage(
        &profile,
        "old",
        "deepseek-chat",
        1000,
        500,
        0.9,
        1,
        now - 40.0 * 86_400.0,
    );

    let text = stdout(&cli(&state, &["insights", "--days", "30"]));
    assert!(text.contains("Tokens:         15"), "{text}");
    assert!(!text.contains("1500"), "{text}");
    assert!(text.contains("recent"), "{text}");

    let empty = stdout(&cli(&state, &["insights", "--days", "0"]));
    assert!(empty.contains("No session data found"), "{empty}");
}

#[tokio::test]
async fn reports_tool_usage_from_tool_call_messages() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    let id: SessionId = "tools-1".parse().unwrap();
    let mut session = SqliteSession::open(profile.clone(), id.clone(), false)
        .await
        .unwrap();
    session
        .append(&[
            Message::User {
                content: "run tools".into(),
            },
            Message::AssistantToolCalls {
                calls: vec![
                    ToolCall {
                        id: "1".into(),
                        name: "terminal".into(),
                        arguments: json!({"command": "ls"}),
                    },
                    ToolCall {
                        id: "2".into(),
                        name: "terminal".into(),
                        arguments: json!({"command": "pwd"}),
                    },
                    ToolCall {
                        id: "3".into(),
                        name: "memory".into(),
                        arguments: json!({"operations": []}),
                    },
                    ToolCall {
                        id: "4".into(),
                        name: "skill_view".into(),
                        arguments: json!({"name": "alpha"}),
                    },
                    ToolCall {
                        id: "5".into(),
                        name: "skill_manage".into(),
                        arguments: json!({"skill": "beta"}),
                    },
                ],
                content: None,
                reasoning: Vec::new(),
            },
        ])
        .await
        .unwrap();
    let connection = Connection::open(profile.join("sessions.sqlite3")).unwrap();
    connection
        .execute(
            "UPDATE session_metadata SET source = 'cli', ended_at = ?1 WHERE session_id = ?2",
            params![now - 60.0, id.as_str()],
        )
        .unwrap();

    let text = stdout(&cli(&state, &["insights"]));
    assert!(text.contains("Tools"), "{text}");
    assert!(
        text.contains("terminal                 2 call(s)"),
        "{text}"
    );
    assert!(
        text.contains("memory                   1 call(s)"),
        "{text}"
    );
}

#[tokio::test]
async fn reports_daily_activity() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    session(&profile, "day-one", 1, "cli", now - 86_400.0).await;
    session(&profile, "day-two", 1, "cli", now - 2.0 * 86_400.0).await;

    let text = stdout(&cli(&state, &["insights"]));
    assert!(text.contains("Activity"), "{text}");
    let today = chrono::Utc::now().date_naive();
    let day_one = (today - chrono::Duration::days(1))
        .format("%b %d")
        .to_string();
    let day_two = (today - chrono::Duration::days(2))
        .format("%b %d")
        .to_string();
    assert!(text.contains(&day_one), "{text}");
    assert!(text.contains(&day_two), "{text}");
    assert!(text.contains("1 session(s)"), "{text}");
    assert!(text.contains("Peak hours:"), "{text}");
    assert!(text.contains("Weekdays:"), "{text}");
    assert!(text.contains("Active days: 2"), "{text}");
}

#[tokio::test]
async fn reports_included_and_unknown_cost_buckets() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    session(&profile, "estimated", 1, "cli", now - 100.0).await;
    session(&profile, "included", 1, "cli", now - 200.0).await;
    session(&profile, "unknown", 1, "cli", now - 300.0).await;
    let connection = Connection::open(profile.join("sessions.sqlite3")).unwrap();
    connection
        .execute(
            "UPDATE session_metadata SET cost_status = 'estimated' WHERE session_id = 'estimated'",
            [],
        )
        .unwrap();
    connection
        .execute(
            "UPDATE session_metadata SET cost_status = 'included' WHERE session_id = 'included'",
            [],
        )
        .unwrap();
    drop(connection);

    let text = stdout(&cli(&state, &["insights"]));
    assert!(text.contains("Estimated cost:"), "{text}");
    assert!(
        text.contains("Included:       1 session(s) (subscription \u{2014} no provider invoice)"),
        "{text}"
    );
    assert!(text.contains("Unknown cost:   1 session(s)"), "{text}");
}

#[tokio::test]
async fn filters_by_started_at_and_excludes_reasoning_from_token_totals() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    session(&profile, "old-start", 1, "cli", now).await;
    let connection = Connection::open(profile.join("sessions.sqlite3")).unwrap();
    connection
        .execute(
            "UPDATE session_metadata SET started_at = ?1, ended_at = ?2 WHERE session_id = 'old-start'",
            params![now - 40.0 * 86400.0, now],
        )
        .unwrap();
    connection
        .execute(
            "UPDATE session_model_usage SET reasoning_tokens = 50 WHERE session_id = 'old-start'",
            [],
        )
        .unwrap();
    drop(connection);

    let recent = stdout(&cli(&state, &["insights", "--days", "7"]));
    assert!(recent.contains("No session data found"), "{recent}");
    let all = stdout(&cli(&state, &["insights", "--days", "90"]));
    assert!(all.contains("Tokens:         0"), "{all}");
}
