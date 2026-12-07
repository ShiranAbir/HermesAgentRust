//! Post-turn background review for gateway sessions: upstream's gateway agents run the same
//! review as interactive chat after a delivered turn. One `Reviewer` lives per session so its
//! cadence counters and its queued review survive between requests; the summary is logged
//! only, since outbound delivery stays disabled.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::background_review::{MainRoute, ReviewSetup, Reviewer};

/// Sessions whose reviewer is kept; past this an arbitrary other one is dropped and its
/// cadence is rebuilt from the stored transcript on its next turn.
const MAX_SESSIONS: usize = 256;

#[derive(Default)]
pub(super) struct GatewayReviews {
    sessions: Mutex<HashMap<String, Arc<Mutex<Reviewer>>>>,
}

impl GatewayReviews {
    /// The session's reviewer, created on first use, with its main route set to this turn's.
    pub(super) fn reviewer(
        &self,
        session: &str,
        setup: ReviewSetup,
        main: MainRoute,
    ) -> Arc<Mutex<Reviewer>> {
        let mut sessions = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(existing) = sessions.get(session) {
            existing
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .set_main(main);
            return Arc::clone(existing);
        }
        if sessions.len() >= MAX_SESSIONS
            && let Some(evict) = sessions.keys().next().cloned()
        {
            sessions.remove(&evict);
        }
        let reviewer = Arc::new(Mutex::new(Reviewer::new(setup, main)));
        sessions.insert(session.to_owned(), Arc::clone(&reviewer));
        reviewer
    }
}
