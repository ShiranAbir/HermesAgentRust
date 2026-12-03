#![forbid(unsafe_code)]

use hermes_contracts::SessionId;
use hermes_sqlite::SqliteSession;

#[tokio::test]
async fn one_writer_at_a_time_and_other_sessions_stay_available() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().to_path_buf();
    let id = SessionId::new_v4();
    let lease = SqliteSession::open(root.clone(), id, false).await.unwrap();

    let second = SqliteSession::open(root.clone(), id, false).await;
    assert!(matches!(second, Err(error) if error.to_string() == "session is in use"));

    let other = SqliteSession::open(root.clone(), SessionId::new_v4(), false).await;
    assert!(other.is_ok());

    drop(lease);
    assert!(SqliteSession::open(root, id, false).await.is_ok());
}
