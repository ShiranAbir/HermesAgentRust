//! Summary-failure cooldown and anti-thrash state of the upstream `ContextCompressor`.
//!
//! Upstream keeps this on the compressor and mirrors it to the session row so a restart or a
//! rebuilt compressor never disarms a guard. Here it is one durable record per session. Times are
//! wall-clock Unix seconds (upstream persists the cooldown and recovery deadline the same way).

use serde_json::{Value, json};

/// `_SUMMARY_FAILURE_COOLDOWN_SECONDS`: no auxiliary provider.
const NO_PROVIDER_COOLDOWN: f64 = 600.0;
/// `_TIMEOUT_COOLDOWN_LADDER`.
const TIMEOUT_LADDER: [f64; 3] = [60.0, 300.0, 900.0];
/// `_ANTI_THRASH_RECOVERY_SECONDS`.
const RECOVERY_SECONDS: f64 = 300.0;
/// `_CONSECUTIVE_OVERLOAD_ABORT_ESCALATION`.
const OVERLOAD_ESCALATION: u32 = 3;
/// Two provider-confirmed ineffective compactions trip the breaker (`_tripped`).
const TRIP_COUNT: u32 = 2;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompactionGuard {
    /// `_ineffective_compression_count`.
    pub ineffective_count: u32,
    /// `_fallback_compression_streak`.
    pub fallback_streak: u32,
    /// `_summary_failure_cooldown_until` (Unix seconds, 0 = none).
    pub cooldown_until: f64,
    pub cooldown_error: Option<String>,
    /// `_anti_thrash_recovery_deadline` (Unix seconds, 0 = disarmed).
    pub recovery_deadline: f64,
    pub timeout_failures: u32,
    pub truncation_failures: u32,
    /// `_consecutive_overload_aborts`.
    pub overload_aborts: u32,
    /// `_verify_compaction_cleared_threshold`: the next real prompt count judges the compaction.
    pub verify_pending: bool,
}

/// Why automatic compaction is not attempted.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Cooldown { remaining: f64 },
    Ineffective { retry_in: f64 },
}

/// What the compaction does after a failed summary request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureAction {
    /// Keep the history unchanged (terminal failure).
    Abort,
    /// Replace the window with the deterministic fallback summary.
    Fallback,
}

struct FailureKind {
    no_provider: bool,
    access: bool,
    timeout: bool,
    json_decode: bool,
    network: bool,
    empty: bool,
    truncated: bool,
    overloaded: bool,
}

fn classify(error: &str) -> FailureKind {
    let err = error.to_lowercase();
    let has = |markers: &[&str]| markers.iter().any(|marker| err.contains(marker));
    FailureKind {
        no_provider: has(&[
            "no llm provider configured",
            "cannot summarize for context compaction",
        ]),
        access: has(&[
            "401",
            "402",
            "403",
            "unauthorized",
            "forbidden",
            "permission",
            "quota",
            "insufficient",
            "billing",
            "invalid api key",
        ]),
        timeout: has(&["timeout", "timed out", "429", "rate limit", "502", "504"]),
        json_decode: has(&["expecting value", "invalid json", "non-json"]),
        network: has(&[
            "connection",
            "error sending request",
            "stream closed",
            "broken pipe",
            "dns",
            "certificate",
            "tls",
        ]),
        empty: has(&[
            "empty content",
            "refusal content",
            "returned none",
            "invalid response",
        ]),
        truncated: has(&["truncated", "finish_reason=length", "output token cap"]),
        overloaded: has(&["overloaded", "at capacity", "over capacity"]),
    }
}

fn short_error(error: &str) -> String {
    let text = error.trim();
    let text = if text.is_empty() { "Error" } else { text };
    if text.chars().count() <= 220 {
        text.to_owned()
    } else {
        let head: String = text.chars().take(217).collect();
        format!("{}...", head.trim_end())
    }
}

impl CompactionGuard {
    pub fn tripped(&self) -> bool {
        self.ineffective_count >= TRIP_COUNT
    }

    /// `_automatic_compression_blocked_locally`: `Some` when auto-compaction must be skipped.
    /// Mutates the recovery deadline and, once it passes, releases one probation probe.
    pub fn check(&mut self, now: f64) -> Option<Block> {
        if self.cooldown_until > now {
            return Some(Block::Cooldown {
                remaining: self.cooldown_until - now,
            });
        }
        if !self.tripped() {
            self.recovery_deadline = 0.0;
            return None;
        }
        if self.recovery_deadline <= 0.0 || self.recovery_deadline - now > RECOVERY_SECONDS {
            self.recovery_deadline = now + RECOVERY_SECONDS;
        } else if now >= self.recovery_deadline {
            self.recovery_deadline = 0.0;
            self.ineffective_count = 1;
            return None;
        }
        Some(Block::Ineffective {
            retry_in: (self.recovery_deadline - now).max(0.0),
        })
    }

    fn arm_cooldown(&mut self, seconds: f64, now: f64, error: &str) {
        // Never shorten a longer live deadline; keep the latest error text.
        self.cooldown_until = self.cooldown_until.max(now + seconds);
        self.cooldown_error = Some(error.to_owned());
    }

    fn ladder(count: &mut u32) -> f64 {
        *count += 1;
        TIMEOUT_LADDER[(*count as usize).min(TIMEOUT_LADDER.len()) - 1]
    }

    /// A healthy summary clears the failure state (`_record_summary_success`).
    pub fn record_summary_success(&mut self) {
        self.cooldown_until = 0.0;
        self.cooldown_error = None;
        self.timeout_failures = 0;
        self.truncation_failures = 0;
        self.overload_aborts = 0;
    }

    /// Classify a failed summary request, arm the cooldown and choose abort or fallback
    /// (`_on_summary_failure` and `_abort_on_summary_failure`). `abort_configured` is
    /// `compression.abort_on_summary_failure`.
    pub fn record_summary_failure(
        &mut self,
        error: &str,
        now: f64,
        abort_configured: bool,
    ) -> FailureAction {
        let kind = classify(error);
        if kind.no_provider {
            self.arm_cooldown(
                NO_PROVIDER_COOLDOWN,
                now,
                "no auxiliary LLM provider configured",
            );
            return if abort_configured {
                FailureAction::Abort
            } else {
                FailureAction::Fallback
            };
        }
        let seconds = if kind.timeout {
            Self::ladder(&mut self.timeout_failures)
        } else if kind.truncated {
            Self::ladder(&mut self.truncation_failures)
        } else if kind.json_decode || kind.network || kind.empty {
            30.0
        } else {
            60.0
        };
        self.arm_cooldown(seconds, now, &short_error(error));
        let mut terminal = kind.access || kind.network || kind.truncated || kind.empty;
        if kind.overloaded && !kind.access {
            self.overload_aborts += 1;
            // Sustained overload stops being terminal and clears stale terminal flags.
            terminal = self.overload_aborts < OVERLOAD_ESCALATION;
        }
        if terminal || abort_configured {
            FailureAction::Abort
        } else {
            FailureAction::Fallback
        }
    }

    /// `record_completed_compaction`: a committed boundary arms the real-usage verdict.
    pub fn record_completed(&mut self, used_fallback: bool) {
        self.verify_pending = true;
        if used_fallback {
            self.fallback_streak += 1;
        } else {
            self.fallback_streak = 0;
        }
        self.overload_aborts = 0;
    }

    /// `record_rejected_compaction`: one strike for a pre-commit rejection.
    pub fn record_rejected(&mut self) {
        self.ineffective_count += 1;
    }

    /// `_apply_real_prompt_verdict`: judge a provider-reported prompt size against the trigger.
    pub fn apply_real_prompt(&mut self, prompt_tokens: u64, threshold_tokens: u64) {
        if prompt_tokens == 0 {
            return;
        }
        if prompt_tokens < threshold_tokens {
            self.ineffective_count = 0;
        } else if self.verify_pending {
            self.ineffective_count += 1;
        }
        self.verify_pending = false;
    }

    pub fn to_json(&self) -> Value {
        json!({
            "ineffective_count": self.ineffective_count,
            "fallback_streak": self.fallback_streak,
            "cooldown_until": self.cooldown_until,
            "cooldown_error": self.cooldown_error,
            "recovery_deadline": self.recovery_deadline,
            "timeout_failures": self.timeout_failures,
            "truncation_failures": self.truncation_failures,
            "overload_aborts": self.overload_aborts,
            "verify_pending": self.verify_pending,
        })
    }

    pub fn from_json(value: &Value) -> Self {
        let count = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_u64)
                .map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
        };
        let seconds = |key: &str| value.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        Self {
            ineffective_count: count("ineffective_count"),
            fallback_streak: count("fallback_streak"),
            cooldown_until: seconds("cooldown_until"),
            cooldown_error: value
                .get("cooldown_error")
                .and_then(Value::as_str)
                .map(str::to_owned),
            recovery_deadline: seconds("recovery_deadline"),
            timeout_failures: count("timeout_failures"),
            truncation_failures: count("truncation_failures"),
            overload_aborts: count("overload_aborts"),
            verify_pending: value
                .get("verify_pending")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeouts_walk_the_ladder_and_fall_back() {
        let mut guard = CompactionGuard::default();
        for (expected, now) in [
            (60.0, 1000.0),
            (300.0, 2000.0),
            (900.0, 3000.0),
            (900.0, 4000.0),
        ] {
            let action = guard.record_summary_failure("request timed out", now, false);
            assert_eq!(action, FailureAction::Fallback);
            assert_eq!(guard.cooldown_until, now + expected);
        }
        guard.record_summary_success();
        assert_eq!(guard, CompactionGuard::default());
    }

    #[test]
    fn the_cooldown_is_never_shortened_and_no_provider_waits_ten_minutes() {
        let mut guard = CompactionGuard::default();
        guard.record_summary_failure("cannot summarize for context compaction", 100.0, false);
        assert_eq!(guard.cooldown_until, 700.0);
        assert_eq!(
            guard.cooldown_error.as_deref(),
            Some("no auxiliary LLM provider configured")
        );
        guard.record_summary_failure("boom", 100.0, false);
        assert_eq!(guard.cooldown_until, 700.0);
        assert_eq!(guard.cooldown_error.as_deref(), Some("boom"));
    }

    #[test]
    fn overload_aborts_until_the_third_strike_then_degrades() {
        let mut guard = CompactionGuard::default();
        let actions: Vec<_> = (0..3)
            .map(|_| guard.record_summary_failure("provider overloaded", 0.0, false))
            .collect();
        assert_eq!(
            actions,
            [
                FailureAction::Abort,
                FailureAction::Abort,
                FailureAction::Fallback
            ]
        );
        guard.record_completed(true);
        assert_eq!(guard.overload_aborts, 0);
        assert_eq!(guard.fallback_streak, 1);
    }

    #[test]
    fn access_and_truncation_failures_are_terminal() {
        for error in [
            "HTTP 403 forbidden",
            "summary was truncated",
            "empty content",
        ] {
            let mut guard = CompactionGuard::default();
            assert_eq!(
                guard.record_summary_failure(error, 0.0, false),
                FailureAction::Abort,
                "{error}"
            );
        }
    }

    #[test]
    fn json_round_trips() {
        let guard = CompactionGuard {
            ineffective_count: 2,
            fallback_streak: 3,
            cooldown_until: 12.5,
            cooldown_error: Some("x".into()),
            recovery_deadline: 99.0,
            timeout_failures: 1,
            truncation_failures: 2,
            overload_aborts: 1,
            verify_pending: true,
        };
        assert_eq!(CompactionGuard::from_json(&guard.to_json()), guard);
    }
}
