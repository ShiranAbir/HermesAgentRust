use std::path::Path;
use std::process::{Command, Output};

use rusqlite::{Connection, params};
use tempfile::TempDir;

fn stats(state: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .args(["--state-dir"])
        .arg(state)
        .args(["sessions", "stats"])
        .output()
        .unwrap()
}

fn create_database(state: &Path) {
    std::fs::create_dir_all(state).unwrap();
    let connection = Connection::open(state.join("sessions.sqlite3")).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE messages (
                id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, role TEXT NOT NULL,
                content TEXT, sequence INTEGER NOT NULL
             );
             CREATE TABLE session_metadata (
                session_id TEXT PRIMARY KEY, source TEXT,
                archived INTEGER NOT NULL DEFAULT 0, auto_archived INTEGER NOT NULL DEFAULT 0
             );",
        )
        .unwrap();
    for (id, source, archived, messages) in [
        ("cli-one", "cli", 0, 2),
        ("cli-two", "cli", 0, 1),
        ("telegram-one", "telegram", 0, 1),
        ("archived-one", "cli", 1, 1),
    ] {
        connection
            .execute(
                "INSERT INTO session_metadata(session_id, source, archived) VALUES(?1, ?2, ?3)",
                params![id, source, archived],
            )
            .unwrap();
        for sequence in 1..=messages {
            connection
                .execute(
                    "INSERT INTO messages(session_id, role, content, sequence) VALUES(?1, 'user', 'PRIVATE', ?2)",
                    params![id, sequence],
                )
                .unwrap();
        }
    }
}

#[test]
fn reports_session_message_source_counts_and_size() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    create_database(&state);
    let output = stats(&state);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Total sessions: 3"), "{stdout}");
    assert!(stdout.contains("Total messages: 5"), "{stdout}");
    assert!(stdout.contains("  cli: 2 sessions"), "{stdout}");
    assert!(stdout.contains("  telegram: 1 sessions"), "{stdout}");
    assert!(stdout.contains("Database size: "), "{stdout}");
    assert!(!stdout.contains("PRIVATE"));
}

#[test]
fn a_missing_database_reports_zero_without_creating_it() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    std::fs::create_dir_all(&state).unwrap();
    let output = stats(&state);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.trim(), "Total sessions: 0\nTotal messages: 0");
    assert!(!state.join("sessions.sqlite3").exists());
}
