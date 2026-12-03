#![forbid(unsafe_code)]

use hermes_contracts::SessionId;
use hermes_sqlite::SqliteSession;

#[tokio::test]
async fn one_writer_at_a_time_and_other_sessions_stay_available() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().to_path_buf();
    let id = SessionId::new_interactive();
    let lease = SqliteSession::open(root.clone(), id.clone(), false)
        .await
        .unwrap();

    let second = SqliteSession::open(root.clone(), id.clone(), false).await;
    assert!(matches!(second, Err(error) if error.to_string() == "session is in use"));

    let other = SqliteSession::open(root.clone(), SessionId::new_interactive(), false).await;
    assert!(other.is_ok());

    drop(lease);
    assert!(SqliteSession::open(root, id, false).await.is_ok());
}

#[tokio::test]
async fn preserves_existing_id_spellings_and_keeps_locks_inside_the_profile() {
    use hermes_contracts::Message;
    use hermes_runtime::Session;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().to_path_buf();

    for spelling in [
        "123e4567-e89b-42d3-a456-426614174000",
        "20261203_091500_AbC123",
        "../imported-session",
    ] {
        let id: SessionId = spelling.parse().unwrap();
        let mut session = SqliteSession::open(root.clone(), id.clone(), false)
            .await
            .unwrap();
        let messages = [Message::User {
            content: spelling.to_owned(),
        }];
        session.append(&messages).await.unwrap();
        drop(session);

        let conflict = SqliteSession::open(root.clone(), id.clone(), false).await;
        assert!(matches!(conflict, Err(error) if error.to_string() == "session ID already exists"));

        let reopened = SqliteSession::open(root.clone(), id, true).await.unwrap();
        assert_eq!(reopened.id().as_str(), spelling);
        assert_eq!(reopened.load().await.unwrap(), messages);
    }

    assert!(
        root.join("locks/123e4567-e89b-42d3-a456-426614174000")
            .is_file()
    );
    assert!(!root.join("imported-session").exists());
    assert_eq!(root.join("locks").read_dir().unwrap().count(), 3);
}
