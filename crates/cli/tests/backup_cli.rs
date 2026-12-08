use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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
    std::fs::create_dir_all(profile.join("cron")).unwrap();
    std::fs::write(profile.join("config.yaml"), "model: {}\n").unwrap();
    std::fs::write(profile.join(".env"), "KEY=value\n").unwrap();
    std::fs::write(profile.join("auth.json"), "{\"credential_pool\":{}}\n").unwrap();
    std::fs::write(profile.join("sessions.sqlite3"), b"db").unwrap();
    std::fs::write(profile.join("cron/jobs.json"), "{}").unwrap();
    profile
}

#[test]
fn quick_snapshot_copies_state_files() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    let output = cli(&state, &["backup", "--quick"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = stdout(&output);
    assert!(text.contains("State snapshot created:"), "{text}");
    assert!(text.contains("snapshot(s) stored"), "{text}");

    let snapshots = profile.join("state-snapshots");
    let entries: Vec<PathBuf> = std::fs::read_dir(&snapshots)
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    assert_eq!(entries.len(), 1);
    let snapshot = &entries[0];
    assert!(snapshot.join("config.yaml").is_file());
    assert!(snapshot.join(".env").is_file());
    assert!(snapshot.join("auth.json").is_file());
    assert!(snapshot.join("sessions.sqlite3").is_file());
    assert!(snapshot.join("cron/jobs.json").is_file());
    let manifest = std::fs::read_to_string(snapshot.join("manifest.json")).unwrap();
    assert!(manifest.contains("config.yaml"), "{manifest}");
    assert!(manifest.contains("auth.json"), "{manifest}");
}

#[test]
fn labels_collide_into_a_suffix() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    for _ in 0..2 {
        let output = cli(&state, &["backup", "--quick", "--label", "test"]);
        assert!(output.status.success());
    }
    let ids: Vec<String> = std::fs::read_dir(profile.join("state-snapshots"))
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.iter().all(|id| id.contains("-test")));
}

#[test]
fn an_invalid_store_with_a_sidecar_and_the_full_backup_fail() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(&state);
    let profile = state.join("profiles/coder");
    std::fs::write(profile.join("sessions.sqlite3-wal"), b"marker").unwrap();
    let sidecar = cli(&state, &["backup", "--quick"]);
    assert!(!sidecar.status.success());
    let text = String::from_utf8_lossy(&sidecar.stderr);
    assert!(
        text.contains("snapshot") || text.contains("not a database"),
        "{text}"
    );

    let full = cli(&state, &["backup"]);
    assert!(!full.status.success());
    assert!(String::from_utf8_lossy(&full.stderr).contains("not ported"));
}

#[test]
fn quick_snapshot_snapshots_a_live_wal_store() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    let db = profile.join("sessions.sqlite3");
    std::fs::remove_file(&db).unwrap();
    let connection = rusqlite::Connection::open(&db).unwrap();
    connection
        .execute_batch(
            "PRAGMA journal_mode=wal; CREATE TABLE t (x INTEGER); INSERT INTO t VALUES (42);",
        )
        .unwrap();

    let output = cli(&state, &["backup", "--quick"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let snapshot = std::fs::read_dir(profile.join("state-snapshots"))
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .next()
        .unwrap();
    let copy = rusqlite::Connection::open(snapshot.join("sessions.sqlite3")).unwrap();
    let value: i64 = copy
        .query_row("SELECT x FROM t", [], |row| row.get(0))
        .unwrap();
    assert_eq!(value, 42);
    drop(connection);
}
