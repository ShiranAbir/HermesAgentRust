use hermes_sqlite::SqliteCronClaims;
use std::sync::Arc;
use tokio::sync::Barrier;

#[tokio::test]
async fn claim_timestamp_is_recorded_and_absent_for_unknown_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteCronClaims::open(dir.path().into()).await.unwrap();
    store.try_claim_at("job", "o", 1234).await.unwrap().unwrap();
    assert_eq!(store.claimed_at("job").await.unwrap(), Some(1234));
    assert_eq!(store.claimed_at("other").await.unwrap(), None);
}

#[tokio::test]
async fn concurrent_claims_have_one_winner_and_survive_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteCronClaims::open(dir.path().into()).await.unwrap();
    let barrier = Arc::new(Barrier::new(12));
    let mut tasks = Vec::new();
    for n in 0..12 {
        let store = store.clone();
        let barrier = barrier.clone();
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            store
                .try_claim("job", &format!("occurrence-{n}"))
                .await
                .unwrap()
        }));
    }
    let mut winners = Vec::new();
    for task in tasks {
        if let Some(claim) = task.await.unwrap() {
            winners.push(claim);
        }
    }
    assert_eq!(winners.len(), 1);
    drop(store);
    let reopened = SqliteCronClaims::open(dir.path().into()).await.unwrap();
    assert_eq!(reopened.get("job").await.unwrap(), Some(winners[0].clone()));
    assert!(reopened.try_claim("job", "next").await.unwrap().is_none());
    assert!(reopened.release(&winners[0]).await.unwrap());
    let next = reopened
        .try_claim("job", &winners[0].occurrence)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(next.token, winners[0].token);
    assert!(!reopened.release(&winners[0]).await.unwrap());
    assert_eq!(reopened.get("job").await.unwrap(), Some(next));
}

#[tokio::test]
async fn independent_jobs_and_invalid_identifiers() {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteCronClaims::open(dir.path().into()).await.unwrap();
    assert!(store.try_claim("", "one").await.is_err());
    assert!(store.try_claim("one", "").await.is_err());
    assert!(store.try_claim("one", "slot").await.unwrap().is_some());
    assert!(store.try_claim("two", "slot").await.unwrap().is_some());
}

#[tokio::test]
async fn terminal_outcomes_fence_replay_and_survive_reopen() {
    use hermes_sqlite::CronOutcome;
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteCronClaims::open(dir.path().into()).await.unwrap();
    let claim = store.try_claim("job", "slot").await.unwrap().unwrap();
    assert!(store.finish(&claim, CronOutcome::Failed).await.unwrap());
    assert!(!store.finish(&claim, CronOutcome::Succeeded).await.unwrap());
    drop(store);
    let store = SqliteCronClaims::open(dir.path().into()).await.unwrap();
    assert_eq!(
        store.outcome("job", "slot").await.unwrap(),
        Some(CronOutcome::Failed)
    );
    assert!(store.get("job").await.unwrap().is_none());
    assert!(store.try_claim("job", "slot").await.unwrap().is_none());
    let next = store.try_claim("job", "next").await.unwrap().unwrap();
    assert!(!store.finish(&claim, CronOutcome::Succeeded).await.unwrap());
    assert_eq!(store.get("job").await.unwrap(), Some(next.clone()));
    assert!(store.finish(&next, CronOutcome::Succeeded).await.unwrap());
    assert_eq!(
        store.outcome("job", "next").await.unwrap(),
        Some(CronOutcome::Succeeded)
    );
}
