use std::collections::{HashMap, HashSet};
use std::time::Duration;

use async_trait::async_trait;
use hermes_contracts::SessionId;
use tokio::sync::Mutex;

use crate::ApprovalDecision;

pub struct ApprovalRequest<'a> {
    pub tool_name: &'a str,
    /// Operator-facing reason supplied by the handler, with sensitive data removed.
    pub description: &'a str,
    /// Handler-owned rule identity. Absent for operations eligible for one-time approval only.
    pub session_rule: Option<&'a str>,
}

pub enum PromptChoice {
    Once,
    Session,
    Deny,
    Unavailable,
}

#[async_trait]
pub trait ApprovalPrompt: Sync {
    /// Ask through a trusted transport. Dropping this future withdraws the request.
    async fn ask(&self, session: &SessionId, request: &ApprovalRequest<'_>) -> PromptChoice;
}

/// In-memory grants for one live conversation in one profile. The host drops
/// this instance when that conversation closes, even if its transcript survives.
pub struct SessionApprovals {
    session: SessionId,
    timeout: Duration,
    grants: Mutex<HashMap<String, HashSet<String>>>,
}

impl SessionApprovals {
    pub fn new(session: SessionId, timeout: Duration) -> Self {
        Self {
            session,
            timeout,
            grants: Mutex::default(),
        }
    }

    pub async fn decide(
        &self,
        session: &SessionId,
        request: &ApprovalRequest<'_>,
        prompt: Option<&dyn ApprovalPrompt>,
    ) -> ApprovalDecision {
        if session != &self.session {
            return ApprovalDecision::Unavailable;
        }

        let rule = request.session_rule.filter(|rule| !rule.is_empty());
        if let Some(rule) = rule
            && self
                .grants
                .lock()
                .await
                .get(request.tool_name)
                .is_some_and(|rules| rules.contains(rule))
        {
            return ApprovalDecision::Approved;
        }

        let Some(prompt) = prompt else {
            return ApprovalDecision::Unavailable;
        };
        match tokio::time::timeout(self.timeout, prompt.ask(session, request)).await {
            Ok(PromptChoice::Once) => ApprovalDecision::Approved,
            Ok(PromptChoice::Session) => {
                let Some(rule) = rule else {
                    return ApprovalDecision::Denied;
                };
                self.grants
                    .lock()
                    .await
                    .entry(request.tool_name.to_owned())
                    .or_default()
                    .insert(rule.to_owned());
                ApprovalDecision::Approved
            }
            Ok(PromptChoice::Deny) => ApprovalDecision::Denied,
            Ok(PromptChoice::Unavailable) => ApprovalDecision::Unavailable,
            Err(_) => ApprovalDecision::TimedOut,
        }
    }
}
