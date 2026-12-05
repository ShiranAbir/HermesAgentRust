//! Pure scheduling primitives. These do not claim jobs, inspect a store, or authorize dispatch.
//! The caller must perform upstream's recovery, claim, occurrence and outage checks separately.
use chrono::{DateTime, Duration, FixedOffset};

/// Plan the next interval from the last run, or from the supplied current time if absent.
/// Arithmetic is elapsed time; the current time offset represents the profile timezone.
/// Fixed offsets cannot represent transitions in an IANA timezone.
pub fn next_interval(
    now: DateTime<FixedOffset>,
    last_run: Option<DateTime<FixedOffset>>,
    minutes: i64,
) -> Option<DateTime<FixedOffset>> {
    last_run
        .unwrap_or(now)
        .with_timezone(now.offset())
        .checked_add_signed(Duration::try_minutes(minutes)?)
}

/// Return a one-shot instant only if it has not run and is no more than 120 seconds late.
/// Input timestamps must already be resolved to absolute instants in the appropriate timezone.
pub fn recover_oneshot(
    now: DateTime<FixedOffset>,
    run_at: DateTime<FixedOffset>,
    has_last_run: bool,
) -> Option<DateTime<FixedOffset>> {
    if !has_last_run && now.signed_duration_since(run_at) <= Duration::seconds(120) {
        Some(run_at)
    } else {
        None
    }
}

/// Upstream's interval catch-up grace, in seconds, without a per-job override.
pub fn interval_grace_seconds(minutes: i64) -> i64 {
    if minutes <= 0 {
        return 120;
    }
    minutes
        .saturating_mul(60)
        .saturating_div(2)
        .clamp(120, 7200)
}

/// Categorize a recurring dispatch after all scheduler-specific eligibility checks.
pub fn dispatch_lateness(lateness_seconds: f64, grace_seconds: i64) -> &'static str {
    if lateness_seconds > grace_seconds as f64 {
        "catch_up"
    } else if lateness_seconds > 300.0 {
        "late"
    } else {
        "on_time"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn time(s: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }
    #[test]
    fn interval_uses_last_run_and_elapsed_time() {
        let now = time("2030-01-01T10:00:00Z");
        let last = time("2030-01-01T10:00:00+02:00");
        assert_eq!(
            next_interval(now, Some(last), 90).unwrap().to_rfc3339(),
            "2030-01-01T09:30:00+00:00"
        );
        assert_eq!(
            next_interval(now, None, 30).unwrap().to_rfc3339(),
            "2030-01-01T10:30:00+00:00"
        );
        assert!(next_interval(now, None, i64::MAX).is_none());
    }
    #[test]
    fn one_shot_grace_is_inclusive_and_completed_is_not_recovered() {
        let now = time("2030-01-01T10:00:00Z");
        assert!(recover_oneshot(now, now - Duration::seconds(120), false).is_some());
        assert!(recover_oneshot(now, now - Duration::seconds(121), false).is_none());
        assert!(recover_oneshot(now, now, true).is_none());
        assert!(recover_oneshot(now, now + Duration::days(1), false).is_some());
    }
    #[test]
    fn grace_and_lateness_boundaries() {
        assert_eq!(interval_grace_seconds(1), 120);
        assert_eq!(interval_grace_seconds(60), 1800);
        assert_eq!(interval_grace_seconds(1000), 7200);
        assert_eq!(dispatch_lateness(300.0, 600), "on_time");
        assert_eq!(dispatch_lateness(600.0, 600), "late");
        assert_eq!(dispatch_lateness(601.0, 600), "catch_up");
    }
}
