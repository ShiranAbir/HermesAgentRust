use std::str::FromStr;

use hermes_contracts::{Message, SessionId};
use hermes_runtime::Session;
use hermes_sqlite::{SqliteSession, read_python_session};
use rusqlite::{Connection, params};
use tempfile::TempDir;

fn create_snapshot(path: &std::path::Path, rows: &[(i64, &str, Option<&str>)]) {
    let connection = Connection::open(path).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, started_at REAL NOT NULL);
             CREATE TABLE messages (
                 id INTEGER PRIMARY KEY,
                 session_id TEXT NOT NULL,
                 role TEXT NOT NULL,
                 content TEXT,
                 tool_call_id TEXT,
                 tool_calls TEXT,
                 tool_name TEXT
             );",
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO sessions(id, started_at) VALUES (?1, 1.0)",
            ["20260103_040506_ab12cd"],
        )
        .unwrap();
    for (id, role, content) in rows {
        connection
            .execute(
                "INSERT INTO messages(id, session_id, role, content) VALUES (?1, ?2, ?3, ?4)",
                params![id, "20260103_040506_ab12cd", role, content],
            )
            .unwrap();
    }
    let mode: String = connection
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
}

fn directory_entries(path: &std::path::Path) -> Vec<std::ffi::OsString> {
    let mut entries = std::fs::read_dir(path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<Vec<_>>();
    entries.sort();
    entries
}

fn insert_python_row(
    path: &std::path::Path,
    id: i64,
    role: &str,
    content: Option<&str>,
    tool_call_id: Option<&str>,
    tool_calls: Option<&str>,
    tool_name: Option<&str>,
) {
    Connection::open(path)
        .unwrap()
        .execute(
            "INSERT INTO messages(id, session_id, role, content, tool_call_id, tool_calls, tool_name) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id,
                "20260103_040506_ab12cd",
                role,
                content,
                tool_call_id,
                tool_calls,
                tool_name
            ],
        )
        .unwrap();
}

#[tokio::test]
async fn imports_ordered_text_with_exact_session_id_and_refuses_duplicates() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("python-snapshot.sqlite3");
    create_snapshot(
        &source,
        &[
            (40, "assistant", Some("answer\nsecond line")),
            (12, "user", Some("  question δ  ")),
            (90, "assistant", Some("final")),
            (100, "user", Some("\0json:\"literal marker text\"")),
        ],
    );
    let source_bytes = std::fs::read(&source).unwrap();
    let source_entries = directory_entries(temp.path());
    let id = SessionId::from_str("20260103_040506_ab12cd").unwrap();
    let messages = read_python_session(&source, &id).unwrap();
    assert_eq!(
        messages,
        vec![
            Message::User {
                content: "  question δ  ".to_owned(),
            },
            Message::Assistant {
                content: "answer\nsecond line".to_owned(),
            },
            Message::Assistant {
                content: "final".to_owned(),
            },
            Message::User {
                content: "literal marker text".to_owned(),
            },
        ]
    );
    assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
    assert_eq!(directory_entries(temp.path()), source_entries);

    let destination_root = temp.path().join("rust-profile");
    let mut destination = SqliteSession::open(destination_root.clone(), id.clone(), false)
        .await
        .unwrap();
    destination.append(&messages).await.unwrap();
    assert_eq!(destination.id(), &id);
    assert_eq!(destination.load().await.unwrap(), messages);
    drop(destination);

    let duplicate = SqliteSession::open(destination_root, id, false).await;
    assert!(duplicate.is_err());
    assert!(
        duplicate
            .err()
            .unwrap()
            .to_string()
            .contains("session ID already exists")
    );
}

#[test]
fn active_sidecar_is_refused_without_changing_source_directory() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("python-snapshot.sqlite3");
    create_snapshot(&source, &[(12, "user", Some("message"))]);
    let sidecar = temp.path().join("python-snapshot.sqlite3-wal");
    std::fs::write(&sidecar, b"active WAL marker").unwrap();
    let entries = directory_entries(temp.path());
    let bytes = [
        (source.clone(), std::fs::read(&source).unwrap()),
        (sidecar.clone(), std::fs::read(&sidecar).unwrap()),
    ];
    let id = SessionId::from_str("20260103_040506_ab12cd").unwrap();
    let error = read_python_session(&source, &id).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("not a standalone SQLite snapshot")
    );
    assert_eq!(directory_entries(temp.path()), entries);
    for (path, original) in bytes {
        assert_eq!(std::fs::read(path).unwrap(), original);
    }
}

#[cfg(unix)]
#[test]
fn snapshot_open_resolves_symlinked_parent_but_refuses_final_symlink() {
    use std::os::unix::fs::symlink;

    let temp = TempDir::new().unwrap();
    let source = temp.path().join("python-snapshot.sqlite3");
    create_snapshot(&source, &[(12, "user", Some("message"))]);
    let parent_link = temp.path().join("parent-link");
    symlink(temp.path(), &parent_link).unwrap();
    let via_parent_link = parent_link.join("python-snapshot.sqlite3");
    let id = SessionId::from_str("20260103_040506_ab12cd").unwrap();
    let messages = read_python_session(&via_parent_link, &id).unwrap();
    assert_eq!(
        messages,
        vec![Message::User {
            content: "message".to_owned()
        }]
    );

    let final_link = temp.path().join("final-link.sqlite3");
    symlink(&source, &final_link).unwrap();
    let error = read_python_session(&final_link, &id).unwrap_err();
    assert!(error.to_string().contains("regular file"));
}

#[test]
fn unsupported_rows_fail_before_any_destination_write() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("python-snapshot.sqlite3");
    create_snapshot(
        &source,
        &[
            (12, "user", Some("keep me")),
            (13, "tool", Some("not text-only")),
        ],
    );
    let id = SessionId::from_str("20260103_040506_ab12cd").unwrap();
    let error = read_python_session(&source, &id).unwrap_err();
    assert!(error.to_string().contains("orphaned Python tool result"));
    assert!(!temp.path().join("rust-profile").exists());
}

#[test]
fn imports_completed_tool_batch_and_adjacent_results() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("python-snapshot.sqlite3");
    create_snapshot(&source, &[(10, "user", Some("question"))]);
    let calls = serde_json::json!([
        {"id":"call-a","type":"function","function":{"name":"lookup","arguments":"{\"q\":\"δ\",\"limit\":2}"}},
        {"id":"call-b","type":"function","function":{"name":"summarize","arguments":"{\"style\":\"short\"}"}}
    ]).to_string();
    insert_python_row(
        &source,
        20,
        "assistant",
        Some("I am checking both sources."),
        None,
        Some(&calls),
        None,
    );
    insert_python_row(
        &source,
        30,
        "tool",
        Some("summary result"),
        Some("call-b"),
        None,
        Some("summarize"),
    );
    insert_python_row(
        &source,
        40,
        "tool",
        Some("lookup result"),
        Some("call-a"),
        None,
        Some("lookup"),
    );

    let id = SessionId::from_str("20260103_040506_ab12cd").unwrap();
    let messages = read_python_session(&source, &id).unwrap();
    assert_eq!(
        messages,
        vec![
            Message::User {
                content: "question".to_owned()
            },
            Message::AssistantToolCalls {
                calls: vec![
                    hermes_contracts::ToolCall {
                        id: "call-a".to_owned(),
                        name: "lookup".to_owned(),
                        arguments: serde_json::json!({"q":"δ", "limit":2}),
                    },
                    hermes_contracts::ToolCall {
                        id: "call-b".to_owned(),
                        name: "summarize".to_owned(),
                        arguments: serde_json::json!({"style":"short"}),
                    },
                ],
                content: Some("I am checking both sources.".to_owned()),
            },
            Message::Tool {
                tool_call_id: "call-b".to_owned(),
                content: "summary result".to_owned(),
                effect_disposition: None,
            },
            Message::Tool {
                tool_call_id: "call-a".to_owned(),
                content: "lookup result".to_owned(),
                effect_disposition: None,
            },
        ]
    );
}

#[test]
fn pending_and_malformed_tool_batches_are_refused() {
    let id = SessionId::from_str("20260103_040506_ab12cd").unwrap();
    for (filename, calls, expected_error) in [
        (
            "pending.sqlite3",
            r#"[{"id":"call-pending","type":"function","function":{"name":"lookup","arguments":"{}"}}]"#,
            "pending Python tool-call batch",
        ),
        (
            "malformed.sqlite3",
            r#"[{"id":"call-bad","type":"function","function":{"name":"lookup","arguments":"{broken"}}]"#,
            "invalid arguments JSON",
        ),
        (
            "unsupported-type.sqlite3",
            r#"[{"id":"call-bad","function":{"name":"lookup","arguments":"{}"}}]"#,
            "unsupported Python tool-call type",
        ),
    ] {
        let temp = TempDir::new().unwrap();
        let source = temp.path().join(filename);
        create_snapshot(&source, &[]);
        insert_python_row(&source, 10, "assistant", None, None, Some(calls), None);
        let error = read_python_session(&source, &id).unwrap_err();
        assert!(error.to_string().contains(expected_error), "{error}");
        assert!(!temp.path().join("rust-profile").exists());
    }
}

#[test]
fn structured_python_content_is_refused_as_non_text() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("python-snapshot.sqlite3");
    create_snapshot(
        &source,
        &[(12, "user", Some("\0json:[{\"type\":\"image\"}]"))],
    );
    let id = SessionId::from_str("20260103_040506_ab12cd").unwrap();
    let error = read_python_session(&source, &id).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("structured content is outside this import slice")
    );
}
