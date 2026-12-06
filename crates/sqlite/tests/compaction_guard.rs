#![forbid(unsafe_code)]

use hermes_contracts::{Message, SessionId};
use hermes_runtime::Session;
use hermes_runtime::compaction::CompactionGuard;
use hermes_sqlite::SqliteSession;

#[tokio::test]
async fn compaction_guard_survives_a_reopen_and_is_per_session() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().to_path_buf();
    let id = SessionId::new_interactive();
    let mut session = SqliteSession::open(root.clone(), id.clone(), false)
        .await
        .unwrap();
    session
        .append(&[Message::User {
            content: "hello".into(),
        }])
        .await
        .unwrap();
    assert_eq!(session.compaction_guard().await.unwrap(), None);

    let guard = CompactionGuard {
        ineffective_count: 2,
        fallback_streak: 1,
        cooldown_until: 1_900_000_000.5,
        cooldown_error: Some("model refused".into()),
        recovery_deadline: 1_900_000_300.0,
        timeout_failures: 2,
        truncation_failures: 0,
        overload_aborts: 1,
        verify_pending: true,
        structural_backoff_until: 1_900_000_100.5,
        structural_len: 7,
        fallback_probe_at: 1_900_000_200.0,
    };
    session.save_compaction_guard(&guard).await.unwrap();
    let mut updated = guard.clone();
    updated.ineffective_count = 1;
    session.save_compaction_guard(&updated).await.unwrap();
    drop(session);

    let reopened = SqliteSession::open(root.clone(), id, true).await.unwrap();
    assert_eq!(reopened.compaction_guard().await.unwrap(), Some(updated));

    let other = SqliteSession::open(root, SessionId::new_interactive(), false)
        .await
        .unwrap();
    assert_eq!(other.compaction_guard().await.unwrap(), None);
}
