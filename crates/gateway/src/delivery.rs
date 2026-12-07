//! Delivery contract modelled on upstream `gateway/delivery.py` (`DeliveryTarget`,
//! `DeliveryRouter`) and `gateway/delivery_ledger.py`. Outbound delivery is disabled: the
//! router reports every non-local target as failed without touching any platform, and the
//! ledger types are record shapes only (no store).

use hermes_sqlite::SqliteDeliveryLedger;

use crate::platform::{PlatformId, SessionSource};

/// One delivery destination: `origin`, `local`, `<platform>` (home channel) or
/// `<platform>:<chat_id>[:<thread_id>]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryTarget {
    pub platform: PlatformId,
    /// `None` means the platform's home channel.
    pub chat_id: Option<String>,
    pub thread_id: Option<String>,
    pub is_origin: bool,
    pub is_explicit: bool,
    /// Raw target when the platform name was not recognised; routing falls back to local but
    /// the name is kept so the failure can be reported (upstream `unknown_platform`).
    pub unknown_platform: Option<String>,
}

impl DeliveryTarget {
    fn local() -> Self {
        Self {
            platform: PlatformId::local(),
            chat_id: None,
            thread_id: None,
            is_origin: false,
            is_explicit: false,
            unknown_platform: None,
        }
    }

    /// Parse a target string. `known` says whether a platform name is registered.
    pub fn parse(
        target: &str,
        origin: Option<&SessionSource>,
        known: impl Fn(&str) -> bool,
    ) -> Self {
        let target = target.trim();
        if target.eq_ignore_ascii_case("origin") {
            return match origin {
                Some(origin) => Self {
                    platform: origin.platform.clone(),
                    chat_id: Some(origin.chat_id.clone()),
                    thread_id: origin.thread_id.clone(),
                    is_origin: true,
                    is_explicit: false,
                    unknown_platform: None,
                },
                None => Self {
                    is_origin: true,
                    ..Self::local()
                },
            };
        }
        if target.eq_ignore_ascii_case("local") {
            return Self::local();
        }
        let mut parts = target.splitn(3, ':');
        let name = parts.next().unwrap_or_default().to_ascii_lowercase();
        if !known(&name) {
            return Self {
                unknown_platform: Some(target.to_owned()),
                ..Self::local()
            };
        }
        let chat_id = parts.next().map(str::to_owned);
        let thread_id = parts.next().map(str::to_owned);
        Self {
            platform: PlatformId::new(&name),
            is_explicit: chat_id.is_some(),
            chat_id,
            thread_id,
            is_origin: false,
            unknown_platform: None,
        }
    }

    pub fn to_target_string(&self) -> String {
        if self.is_origin {
            return "origin".to_owned();
        }
        if let Some(raw) = &self.unknown_platform {
            return raw.clone();
        }
        if self.platform == PlatformId::local() {
            return "local".to_owned();
        }
        let mut out = self.platform.to_string();
        if let Some(chat) = &self.chat_id {
            out.push(':');
            out.push_str(chat);
            if let Some(thread) = &self.thread_id {
                out.push(':');
                out.push_str(thread);
            }
        }
        out
    }
}

/// Outcome of delivering to one target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryResult {
    pub target: String,
    pub success: bool,
    pub message_id: Option<String>,
    pub error: Option<String>,
}

/// Lifecycle of a ledger record (upstream `delivery_ledger.py`, simplified).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerState {
    Pending,
    Delivered,
    Failed,
    /// Gave up: the target is unreachable.
    Dead,
}

/// Durable record of one delivery attempt series. Shape only; no store is implemented.
#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryLedgerRecord {
    pub id: String,
    pub target: String,
    pub job_id: Option<String>,
    pub state: LedgerState,
    pub attempts: u32,
    pub created_at: f64,
    pub last_error: Option<String>,
    pub next_attempt_at: Option<f64>,
}

pub const OUTBOUND_DISABLED: &str = "outbound delivery is disabled";

/// Routes content to targets. Outbound transports are not implemented, so the default router
/// refuses every non-local target; when a ledger is configured, every attempt is recorded there.
#[derive(Default)]
pub struct DeliveryRouter {
    ledger: Option<SqliteDeliveryLedger>,
}

impl DeliveryRouter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record every attempt in the profile's durable delivery ledger.
    pub fn with_ledger(ledger: SqliteDeliveryLedger) -> Self {
        Self {
            ledger: Some(ledger),
        }
    }

    /// Refuse every target, recording each attempt when a ledger is configured.
    pub fn deliver(&self, targets: &[DeliveryTarget]) -> Vec<DeliveryResult> {
        self.deliver_with(targets, refused, now())
    }

    /// Deliver through `send`, recording the obligation, attempt and outcome transitions.
    pub fn deliver_with(
        &self,
        targets: &[DeliveryTarget],
        send: impl Fn(&DeliveryTarget) -> DeliveryResult,
        now: f64,
    ) -> Vec<DeliveryResult> {
        targets
            .iter()
            .map(|target| {
                let id = format!("delivery-{}", uuid::Uuid::new_v4());
                if let Some(ledger) = &self.ledger {
                    let _ = ledger.record(&id, &target.to_target_string(), None, now);
                    let _ = ledger.mark_attempting(&id, now);
                }
                let result = send(target);
                if let Some(ledger) = &self.ledger {
                    if result.success {
                        let _ = ledger.mark_delivered(&id, now);
                    } else {
                        let error = result.error.as_deref().unwrap_or("delivery failed");
                        let _ = ledger.mark_failed(&id, error, Some(now + 30.0), now);
                    }
                }
                result
            })
            .collect()
    }
}

fn refused(target: &DeliveryTarget) -> DeliveryResult {
    let error = match &target.unknown_platform {
        Some(raw) => format!("unknown_platform: {raw}"),
        None => OUTBOUND_DISABLED.to_owned(),
    };
    DeliveryResult {
        target: target.to_target_string(),
        success: false,
        message_id: None,
        error: Some(error),
    }
}

fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(name: &str) -> bool {
        matches!(name, "telegram" | "api_server")
    }

    #[test]
    fn parses_platform_chat_and_thread() {
        let target = DeliveryTarget::parse("Telegram:123:9", None, known);
        assert_eq!(target.platform.as_str(), "telegram");
        assert_eq!(target.chat_id.as_deref(), Some("123"));
        assert_eq!(target.thread_id.as_deref(), Some("9"));
        assert!(target.is_explicit);
        assert_eq!(target.to_target_string(), "telegram:123:9");
    }

    #[test]
    fn bare_platform_is_home_channel() {
        let target = DeliveryTarget::parse("telegram", None, known);
        assert!(target.chat_id.is_none() && !target.is_explicit);
        assert_eq!(target.to_target_string(), "telegram");
    }

    #[test]
    fn origin_uses_source_or_falls_back_to_local() {
        let mut source = SessionSource::new(PlatformId::new("telegram"), "7");
        source.thread_id = Some("3".into());
        let target = DeliveryTarget::parse("origin", Some(&source), known);
        assert!(target.is_origin);
        assert_eq!(target.chat_id.as_deref(), Some("7"));
        assert_eq!(target.thread_id.as_deref(), Some("3"));
        let target = DeliveryTarget::parse("origin", None, known);
        assert_eq!(target.platform, PlatformId::local());
        assert_eq!(target.to_target_string(), "origin");
    }

    #[test]
    fn unknown_platform_is_preserved() {
        let target = DeliveryTarget::parse("nope:1", None, known);
        assert_eq!(target.platform, PlatformId::local());
        assert_eq!(target.to_target_string(), "nope:1");
    }

    #[test]
    fn router_refuses_all_targets() {
        let targets = vec![
            DeliveryTarget::parse("telegram:1", None, known),
            DeliveryTarget::parse("nope", None, known),
        ];
        let results = DeliveryRouter::new().deliver(&targets);
        assert!(results.iter().all(|result| !result.success));
        assert_eq!(results[0].error.as_deref(), Some(OUTBOUND_DISABLED));
        assert_eq!(results[1].error.as_deref(), Some("unknown_platform: nope"));
    }
    #[test]
    fn ledgered_delivery_records_success_and_failure() {
        let temporary = tempfile::tempdir().unwrap();
        let ledger = SqliteDeliveryLedger::open(temporary.path().to_owned());
        let router = DeliveryRouter::with_ledger(ledger.clone());
        let targets = vec![
            DeliveryTarget::parse("telegram:1", None, known),
            DeliveryTarget::parse("nope:1", None, known),
        ];
        let results = router.deliver_with(
            &targets,
            |target| {
                if target.unknown_platform.is_some() {
                    DeliveryResult {
                        target: target.to_target_string(),
                        success: false,
                        message_id: None,
                        error: Some("unknown platform".into()),
                    }
                } else {
                    DeliveryResult {
                        target: target.to_target_string(),
                        success: true,
                        message_id: Some("m1".into()),
                        error: None,
                    }
                }
            },
            100.0,
        );
        assert!(results[0].success);
        assert!(!results[1].success);

        let rows = ledger.list().unwrap();
        assert_eq!(rows.len(), 2);
        let delivered = rows.iter().find(|row| row.target == "telegram:1").unwrap();
        assert_eq!(delivered.state, hermes_sqlite::DeliveryState::Delivered);
        assert_eq!(delivered.attempts, 1);
        let failed = rows.iter().find(|row| row.target == "nope:1").unwrap();
        assert_eq!(failed.state, hermes_sqlite::DeliveryState::Failed);
        assert_eq!(failed.last_error.as_deref(), Some("unknown platform"));
        assert_eq!(failed.next_attempt_at, Some(130.0));
    }
}
