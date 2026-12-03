use std::time::Duration;

use async_trait::async_trait;
use hermes_contracts::SessionId;
use hermes_runtime::ApprovalDecision;
use hermes_runtime::approval::{
    ApprovalPrompt, ApprovalRequest, ApprovalScope, PromptChoice, SessionApprovals,
};
use hermes_sqlite::SqliteApprovalGrants;

struct Always;

#[async_trait]
impl ApprovalPrompt for Always {
    async fn ask(&self, _: &SessionId, request: &ApprovalRequest<'_>) -> PromptChoice {
        assert!(matches!(request.scope, ApprovalScope::Permanent("publish")));
        PromptChoice::Always
    }
}

#[tokio::test]
async fn permanent_grants_survive_reopen_and_are_revocable_in_one_profile() {
    let root = tempfile::tempdir().unwrap();
    let primary = root.path().join("primary");
    let store = SqliteApprovalGrants::open(primary.clone()).await.unwrap();
    let id = SessionId::new_interactive();
    let request = ApprovalRequest {
        tool_name: "notification",
        description: "Send the test notification",
        scope: ApprovalScope::Permanent("publish"),
    };
    let approvals =
        SessionApprovals::new(id.clone(), Duration::from_secs(1)).with_permanent_grants(&store);
    assert_eq!(
        approvals.decide(&id, &request, Some(&Always)).await,
        ApprovalDecision::Approved
    );
    drop(approvals);
    drop(store);

    let primary = SqliteApprovalGrants::open(primary).await.unwrap();
    let secondary = SqliteApprovalGrants::open(root.path().join("secondary"))
        .await
        .unwrap();
    assert_eq!(
        primary.list().await.unwrap(),
        [("notification".into(), "publish".into())]
    );
    assert!(secondary.list().await.unwrap().is_empty());
    let other_session = SessionId::new_interactive();
    let approvals = SessionApprovals::new(other_session.clone(), Duration::from_secs(1))
        .with_permanent_grants(&primary);
    assert_eq!(
        approvals.decide(&other_session, &request, None).await,
        ApprovalDecision::Approved
    );
    let limited = ApprovalRequest {
        scope: ApprovalScope::Session("publish"),
        ..request
    };
    assert_eq!(
        approvals.decide(&other_session, &limited, None).await,
        ApprovalDecision::Unavailable
    );
    let separate = SessionApprovals::new(other_session.clone(), Duration::from_secs(1))
        .with_permanent_grants(&secondary);
    assert_eq!(
        separate.decide(&other_session, &request, None).await,
        ApprovalDecision::Unavailable
    );
    primary.revoke("notification", "publish").await.unwrap();
    assert_eq!(
        approvals.decide(&other_session, &request, None).await,
        ApprovalDecision::Unavailable
    );
}
