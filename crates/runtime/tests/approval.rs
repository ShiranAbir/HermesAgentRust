use std::future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use hermes_contracts::SessionId;
use hermes_runtime::ApprovalDecision;
use hermes_runtime::approval::{
    ApprovalPrompt, ApprovalRequest, ApprovalScope, PromptChoice, SessionApprovals,
};

const REQUEST: ApprovalRequest<'static> = ApprovalRequest {
    tool_name: "test_tool",
    description: "Send the test notification",
    scope: ApprovalScope::Session("notification"),
};

struct Choose(fn() -> PromptChoice);

#[async_trait]
impl ApprovalPrompt for Choose {
    async fn ask(&self, _: &SessionId, _: &ApprovalRequest<'_>) -> PromptChoice {
        (self.0)()
    }
}

#[tokio::test]
async fn once_and_denial_leave_no_grant() {
    let id = SessionId::new_interactive();
    let approvals = SessionApprovals::new(id.clone(), Duration::from_secs(1));
    for (prompt, expected) in [
        (Choose(|| PromptChoice::Once), ApprovalDecision::Approved),
        (Choose(|| PromptChoice::Deny), ApprovalDecision::Denied),
        (
            Choose(|| PromptChoice::Unavailable),
            ApprovalDecision::Unavailable,
        ),
    ] {
        assert_eq!(
            approvals.decide(&id, &REQUEST, Some(&prompt)).await,
            expected
        );
        assert_eq!(
            approvals.decide(&id, &REQUEST, None).await,
            ApprovalDecision::Unavailable
        );
    }
}

#[tokio::test]
async fn session_grant_matches_conversation_tool_and_rule() {
    let id = SessionId::new_interactive();
    let approvals = SessionApprovals::new(id.clone(), Duration::from_secs(1));
    assert_eq!(
        approvals
            .decide(&id, &REQUEST, Some(&Choose(|| PromptChoice::Session)))
            .await,
        ApprovalDecision::Approved
    );
    let unexpected = Choose(|| panic!("a cached grant must skip the prompt"));
    assert_eq!(
        approvals.decide(&id, &REQUEST, Some(&unexpected)).await,
        ApprovalDecision::Approved
    );
    for request in [
        ApprovalRequest {
            tool_name: "another_tool",
            ..REQUEST
        },
        ApprovalRequest {
            scope: ApprovalScope::Session("another_rule"),
            ..REQUEST
        },
        ApprovalRequest {
            scope: ApprovalScope::Once,
            ..REQUEST
        },
    ] {
        assert_eq!(
            approvals.decide(&id, &request, None).await,
            ApprovalDecision::Unavailable
        );
    }
    let another = SessionId::new_interactive();
    assert_eq!(
        approvals
            .decide(&another, &REQUEST, Some(&unexpected))
            .await,
        ApprovalDecision::Unavailable
    );
    let reopened = SessionApprovals::new(id.clone(), Duration::from_secs(1));
    assert_eq!(
        reopened.decide(&id, &REQUEST, None).await,
        ApprovalDecision::Unavailable
    );
}

#[tokio::test]
async fn one_time_only_request_rejects_a_wider_grant() {
    let id = SessionId::new_interactive();
    let approvals = SessionApprovals::new(id.clone(), Duration::from_secs(1));
    for scope in [ApprovalScope::Once, ApprovalScope::Session("")] {
        let request = ApprovalRequest { scope, ..REQUEST };
        assert_eq!(
            approvals
                .decide(&id, &request, Some(&Choose(|| PromptChoice::Session)))
                .await,
            ApprovalDecision::Denied
        );
    }
}

struct PendingPrompt(AtomicBool);

#[async_trait]
impl ApprovalPrompt for PendingPrompt {
    async fn ask(&self, _: &SessionId, _: &ApprovalRequest<'_>) -> PromptChoice {
        struct Withdraw<'a>(&'a AtomicBool);
        impl Drop for Withdraw<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let _withdraw = Withdraw(&self.0);
        future::pending().await
    }
}

#[tokio::test]
async fn timeout_withdraws_the_prompt_and_leaves_no_grant() {
    let id = SessionId::new_interactive();
    let approvals = SessionApprovals::new(id.clone(), Duration::from_millis(1));
    let prompt = PendingPrompt(AtomicBool::new(false));
    assert_eq!(
        approvals.decide(&id, &REQUEST, Some(&prompt)).await,
        ApprovalDecision::TimedOut
    );
    assert!(prompt.0.load(Ordering::Relaxed));
    assert_eq!(
        approvals.decide(&id, &REQUEST, None).await,
        ApprovalDecision::Unavailable
    );
}
