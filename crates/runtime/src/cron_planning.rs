//! Pure scheduling primitives. These do not claim jobs, inspect a store, or authorize dispatch.
//! The caller must perform upstream's recovery, claim, occurrence and outage checks separately.
use chrono::{DateTime, Duration, FixedOffset, Offset, TimeZone, Utc};
use chrono_tz::Tz;

use crate::cron_expression::{CronError, CronExpression};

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

/// Recurrence data needed to propose recovery of a missing `next_run_at`.
/// One-shot timestamps must already be normalized aware instants; resolving naive
/// wall times and their fold/gap ambiguity remains the caller's responsibility.
pub enum MissingNextRunSchedule {
    Once {
        run_at: DateTime<FixedOffset>,
        has_last_run: bool,
    },
    Interval {
        minutes: i64,
    },
}

/// A pure proposal only. `Skip` means recovery is ineligible or unsafe to compute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingNextRunPlan {
    Recover(DateTime<FixedOffset>),
    Skip,
}

/// Propose the pinned missing-next-run recovery for an explicitly normalized input.
/// One-shots keep their aware `run_at` instant if it has no `last_run_at` and is at
/// most 120 elapsed seconds late. Intervals advance from `now` by elapsed minutes,
/// then render the proposed instant in the supplied profile IANA zone, matching
/// `compute_next_run(schedule, now.isoformat(), timezone=...)`. Nonpositive intervals
/// and checked time arithmetic failures return `Skip`; this helper does no writes.
pub fn recover_missing_next_run(
    now: DateTime<FixedOffset>,
    schedule: MissingNextRunSchedule,
    profile_zone: Tz,
) -> MissingNextRunPlan {
    match schedule {
        MissingNextRunSchedule::Once {
            run_at,
            has_last_run,
        } => recover_oneshot(now, run_at, has_last_run)
            .map(MissingNextRunPlan::Recover)
            .unwrap_or(MissingNextRunPlan::Skip),
        MissingNextRunSchedule::Interval { minutes } if minutes > 0 => {
            let utc_anchor = now.with_timezone(&Utc).fixed_offset();
            let Some(next) = next_interval(utc_anchor, None, minutes) else {
                return MissingNextRunPlan::Skip;
            };
            let utc = next.naive_utc();
            let offset = profile_zone.offset_from_utc_datetime(&utc).fix();
            if utc.checked_add_offset(offset).is_none() {
                return MissingNextRunPlan::Skip;
            }
            MissingNextRunPlan::Recover(next.with_timezone(&offset))
        }
        MissingNextRunSchedule::Interval { .. } => MissingNextRunPlan::Skip,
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

/// Resolve upstream's ordinary cron catch-up grace from the cadence at this explicit
/// profile-local timestamp. Without a per-job override, half the next-occurrence gap
/// is clamped to 120 seconds through two hours; schedules that cannot produce a
/// cadence use the 120-second fallback. A cadence that crosses an unsupported local
/// DST gap/fold returns an error rather than guessing. An override is already normalized
/// seconds and receives only upstream's 120-second floor. This helper is pure and
/// uncached; it does not reproduce the scheduler's per-expression cadence cache.
pub fn cron_grace_seconds(
    expression: &CronExpression,
    anchor: DateTime<FixedOffset>,
    zone: Tz,
    override_seconds: Option<u64>,
) -> Result<u64, CronError> {
    if let Some(seconds) = override_seconds {
        return Ok(seconds.max(120));
    }
    Ok(expression
        .cadence_seconds(anchor, zone)?
        .map(|period| (period / 2).clamp(120, 7200) as u64)
        .unwrap_or(120))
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

/// Schedule forms supported by the pure due planner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schedule {
    Interval { minutes: i64 },
    Once,
}

/// Inputs already resolved by the scheduler after its store and claim checks.
/// `eligible` must account for enabled/state/pause, claims, occurrence fencing,
/// pending slots and one-shot dispatch limits. A false value cannot dispatch.
#[derive(Debug, Clone, Copy)]
pub struct DueInput {
    pub schedule: Schedule,
    pub next_run: DateTime<FixedOffset>,
    pub eligible: bool,
    pub manual: bool,
    /// Effective catch-up policy, after applying per-job and profile settings.
    pub catch_up: bool,
    /// Effective interval grace override in seconds, if present.
    pub grace_override_seconds: Option<u64>,
    /// A qualifying dispatch hold or outage extends one-shot eligibility.
    pub oneshot_grace_extended: bool,
}

/// A tentative decision, never a claim or authorization to execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuePlan {
    Ineligible,
    Future,
    /// Invalid schedule advancement or time arithmetic; the scheduler must investigate.
    NeedsRecovery,
    /// An eligible occurrence, with an optional provisional recurring advancement.
    Due {
        provisional_next: Option<DateTime<FixedOffset>>,
    },
    /// The scheduler should skip this occurrence and handle its ledger/retirement.
    Missed {
        provisional_next: Option<DateTime<FixedOffset>>,
    },
}

/// Plan one already-normalized occurrence. Callers must still acquire durable claims,
/// apply writes atomically and perform all execution-time fencing before dispatch.
/// Malformed/naive timestamps and recovery of missing next-run values are outside
/// this planner's contract. Use `plan_cron_due` for numeric cron expressions.
pub fn plan_due(now: DateTime<FixedOffset>, input: DueInput) -> DuePlan {
    if !input.eligible {
        return DuePlan::Ineligible;
    }
    if matches!(input.schedule, Schedule::Interval { minutes } if minutes < 0) {
        return DuePlan::NeedsRecovery;
    }
    if input.next_run > now {
        return DuePlan::Future;
    }
    let lateness = now.signed_duration_since(input.next_run);
    match input.schedule {
        Schedule::Once => {
            if lateness > Duration::seconds(120) && !input.catch_up && !input.oneshot_grace_extended
            {
                DuePlan::Missed {
                    provisional_next: None,
                }
            } else {
                DuePlan::Due {
                    provisional_next: None,
                }
            }
        }
        Schedule::Interval { minutes } => {
            let grace = input
                .grace_override_seconds
                .map(|seconds| seconds.max(120).min(i64::MAX as u64) as i64)
                .unwrap_or_else(|| interval_grace_seconds(minutes));
            if input.manual || lateness <= Duration::try_seconds(grace).unwrap_or(Duration::MAX) {
                return DuePlan::Due {
                    provisional_next: None,
                };
            }
            let Some(next) = next_interval(now, None, minutes) else {
                return DuePlan::NeedsRecovery;
            };
            if input.catch_up || next <= now {
                DuePlan::Due {
                    provisional_next: Some(next),
                }
            } else {
                DuePlan::Missed {
                    provisional_next: Some(next),
                }
            }
        }
    }
}

/// Inputs for one already-normalized cron occurrence. For nonmanual jobs,
/// the caller must validate that `next_run` belongs to the expression and resolve eligibility,
/// effective catch-up policy, and effective grace. `cron_grace_seconds` computes an
/// uncached cadence in the supplied profile timezone; it cannot reproduce upstream's
/// per-expression scheduler cache and can reject cadences across local DST gaps/folds.
pub struct CronDueInput<'a> {
    pub expression: &'a CronExpression,
    pub zone: Tz,
    pub next_run: DateTime<FixedOffset>,
    pub eligible: bool,
    pub manual: bool,
    pub catch_up: bool,
    /// Already resolved grace in seconds, including the upstream 120-second floor.
    pub effective_grace_seconds: u64,
}

/// Plan one cron occurrence without reading or writing a job store, claiming it,
/// or authorizing execution. `provisional_next` is the pinned Python wall-time
/// calculation from `now` when a missed recurring occurrence is fast-forwarded.
/// Missing/stale occurrence recovery, Python's cadence cache, occurrence ledgers,
/// claims, and all execution-time checks remain the caller's responsibility.
pub fn plan_cron_due(now: DateTime<FixedOffset>, input: CronDueInput<'_>) -> DuePlan {
    if !input.eligible {
        return DuePlan::Ineligible;
    }
    if input.next_run > now {
        return DuePlan::Future;
    }
    let lateness = now.signed_duration_since(input.next_run);
    let grace = Duration::try_seconds(input.effective_grace_seconds.min(i64::MAX as u64) as i64)
        .unwrap_or(Duration::MAX);
    if input.manual || lateness <= grace {
        return DuePlan::Due {
            provisional_next: None,
        };
    }
    let Ok(next) = input.expression.next_after(now, input.zone) else {
        return DuePlan::NeedsRecovery;
    };
    if input.catch_up || next <= now {
        DuePlan::Due {
            provisional_next: Some(next),
        }
    } else {
        DuePlan::Missed {
            provisional_next: Some(next),
        }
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
    #[test]
    fn due_plans_interval_misses_and_manual_triggers() {
        let now = time("2030-01-01T10:00:00Z");
        let mut input = DueInput {
            schedule: Schedule::Interval { minutes: 10 },
            next_run: now - Duration::seconds(301),
            eligible: true,
            manual: false,
            catch_up: false,
            grace_override_seconds: None,
            oneshot_grace_extended: false,
        };
        let next = Some(now + Duration::minutes(10));
        assert_eq!(
            plan_due(now, input),
            DuePlan::Missed {
                provisional_next: next
            }
        );
        input.catch_up = true;
        assert_eq!(
            plan_due(now, input),
            DuePlan::Due {
                provisional_next: next
            }
        );
        input.manual = true;
        assert_eq!(
            plan_due(now, input),
            DuePlan::Due {
                provisional_next: None
            }
        );
        input.manual = false;
        input.next_run = now - Duration::seconds(300);
        assert_eq!(
            plan_due(now, input),
            DuePlan::Due {
                provisional_next: None
            }
        );
        input.next_run = now + Duration::seconds(1);
        assert_eq!(plan_due(now, input), DuePlan::Future);
        input.eligible = false;
        assert_eq!(plan_due(now, input), DuePlan::Ineligible);
    }

    #[test]
    fn due_plans_one_shot_grace_and_recovery_guards() {
        let now = time("2030-01-01T10:00:00Z");
        let mut input = DueInput {
            schedule: Schedule::Once,
            next_run: now - Duration::seconds(120),
            eligible: true,
            manual: false,
            catch_up: false,
            grace_override_seconds: None,
            oneshot_grace_extended: false,
        };
        assert_eq!(
            plan_due(now, input),
            DuePlan::Due {
                provisional_next: None
            }
        );
        input.next_run -= Duration::seconds(1);
        assert_eq!(
            plan_due(now, input),
            DuePlan::Missed {
                provisional_next: None
            }
        );
        input.oneshot_grace_extended = true;
        assert_eq!(
            plan_due(now, input),
            DuePlan::Due {
                provisional_next: None
            }
        );
        input.oneshot_grace_extended = false;
        input.catch_up = true;
        assert_eq!(
            plan_due(now, input),
            DuePlan::Due {
                provisional_next: None
            }
        );
        input.schedule = Schedule::Interval { minutes: -1 };
        assert_eq!(plan_due(now, input), DuePlan::NeedsRecovery);
    }

    #[test]
    fn interval_override_is_floored_and_respects_subsecond_lateness() {
        let now = time("2030-01-01T10:00:00Z");
        let mut input = DueInput {
            schedule: Schedule::Interval { minutes: 60 },
            next_run: now - Duration::seconds(120),
            eligible: true,
            manual: false,
            catch_up: false,
            grace_override_seconds: Some(0),
            oneshot_grace_extended: false,
        };
        assert_eq!(
            plan_due(now, input),
            DuePlan::Due {
                provisional_next: None
            }
        );
        input.next_run -= Duration::milliseconds(1);
        assert_eq!(
            plan_due(now, input),
            DuePlan::Missed {
                provisional_next: Some(now + Duration::minutes(60))
            }
        );
    }
}
