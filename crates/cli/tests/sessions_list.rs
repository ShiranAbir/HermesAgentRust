use std::process::{Command, Output};

use rusqlite::{Connection, params};
use tempfile::TempDir;

fn list(state: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .args(["--state-dir"])
        .arg(state)
        .args(["sessions", "list"])
        .args(args)
        .output()
        .unwrap()
}

fn list_profile(state: &std::path::Path, profile: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .args(["--state-dir"])
        .arg(state)
        .args(["--profile", profile, "sessions", "list"])
        .output()
        .unwrap()
}

#[test]
fn lists_recent_human_sessions_and_respects_all_source_and_limit() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    std::fs::create_dir_all(&state).unwrap();
    let path = state.join("sessions.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE messages (
            id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, role TEXT NOT NULL,
            content TEXT, sequence INTEGER NOT NULL, timestamp REAL
         );
         CREATE TABLE session_metadata (
            session_id TEXT PRIMARY KEY, source TEXT, title TEXT, started_at REAL, ended_at REAL,
            message_count INTEGER NOT NULL DEFAULT 0, tool_call_count INTEGER NOT NULL DEFAULT 0
         );",
        )
        .unwrap();
    for (id, source, title, timestamp, count) in [
        ("human-new", "cli", "Newest", 300.0, 1),
        ("automated", "cron", "Job", 400.0, 1),
        ("empty", "telegram", "Empty", 500.0, 0),
        ("human-old", "telegram", "Older", 100.0, 1),
    ] {
        connection.execute(
            "INSERT INTO session_metadata(session_id,source,title,started_at,message_count) VALUES(?1,?2,?3,?4,?5)",
            params![id, source, title, timestamp, count],
        ).unwrap();
        if count > 0 {
            connection.execute(
                "INSERT INTO messages(session_id,role,content,sequence,timestamp) VALUES(?1,'user','PRIVATE_TRANSCRIPT',1,?2)",
                params![id, timestamp],
            ).unwrap();
        }
    }
    drop(connection);
    let before = std::fs::read(&path).unwrap();
    let output = list(&state, &[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.find("human-new").unwrap() < stdout.find("human-old").unwrap());
    assert!(!stdout.contains("automated"));
    assert!(!stdout.contains("empty"));
    assert!(!stdout.contains("PRIVATE_TRANSCRIPT"));
    assert_eq!(std::fs::read(&path).unwrap(), before);

    let source = list(&state, &["--source", "telegram"]);
    assert!(
        source.status.success(),
        "{}",
        String::from_utf8_lossy(&source.stderr)
    );
    let source = String::from_utf8(source.stdout).unwrap();
    assert!(source.contains("human-old"));
    assert!(source.contains("empty"));
    assert!(!source.contains("human-new"));

    let all = list(&state, &["--all"]);
    let all = String::from_utf8(all.stdout).unwrap();
    assert!(all.contains("human-new"));
    assert!(all.contains("automated"));
    assert!(all.contains("empty"));
}

#[test]
fn rejects_bad_limits_and_sqlite_sidecars_without_creating_database() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    std::fs::create_dir_all(&state).unwrap();
    let invalid = list(&state, &["--limit", "0"]);
    assert!(!invalid.status.success());
    assert!(!state.join("sessions.sqlite3").exists());

    let path = state.join("sessions.sqlite3");
    Connection::open(&path).unwrap().execute_batch(
        "CREATE TABLE messages (id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, content TEXT, sequence INTEGER); CREATE TABLE session_metadata(session_id TEXT PRIMARY KEY);",
    ).unwrap();
    std::fs::write(path.with_file_name("sessions.sqlite3-wal"), b"marker").unwrap();
    let output = list(&state, &[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("sidecar"));
}

#[test]
fn missing_database_is_empty_and_named_profile_is_scoped() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    std::fs::create_dir_all(&state).unwrap();
    let missing = list(&state, &[]);
    assert!(missing.status.success());
    assert_eq!(
        String::from_utf8(missing.stdout).unwrap(),
        "No sessions found.\n"
    );
    assert!(!state.join("sessions.sqlite3").exists());

    let profile = state.join("profiles/work");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("config.yaml"), "{}\n").unwrap();
    let db = Connection::open(profile.join("sessions.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TABLE messages(id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, sequence INTEGER); \
         CREATE TABLE session_metadata(session_id TEXT PRIMARY KEY, source TEXT, title TEXT, \
         started_at REAL, ended_at REAL, message_count INTEGER); \
         INSERT INTO session_metadata VALUES('only-work','cli','Scoped',1,NULL,1); \
         INSERT INTO messages(session_id,role,sequence) VALUES('only-work','user',1);",
    ).unwrap();
    drop(db);
    let selected = list_profile(&state, "work");
    assert!(
        selected.status.success(),
        "{}",
        String::from_utf8_lossy(&selected.stderr)
    );
    assert!(
        String::from_utf8(selected.stdout)
            .unwrap()
            .contains("only-work")
    );
    let default = list(&state, &[]);
    assert!(default.status.success());
    assert!(
        !String::from_utf8(default.stdout)
            .unwrap()
            .contains("only-work")
    );
}
