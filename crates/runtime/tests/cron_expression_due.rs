use chrono::DateTime;
use hermes_runtime::{
    cron_expression::CronExpression,
    cron_planning::{CronDueInput, DuePlan, plan_cron_due},
};
use serde_json::Value;

#[test]
fn cron_due_fixture_matches_pinned_python_scan() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/cron_expression_due.json")).unwrap();
    let now = DateTime::parse_from_rfc3339(fixture["now"].as_str().unwrap()).unwrap();
    for job in fixture["cases"].as_array().unwrap() {
        let id = job["id"].as_str().unwrap();
        let next = DateTime::parse_from_rfc3339(job["next_run_at"].as_str().unwrap()).unwrap();
        let expr = CronExpression::parse(job["schedule"]["expr"].as_str().unwrap()).unwrap();
        let actual = plan_cron_due(
            now,
            CronDueInput {
                expression: &expr,
                zone: job["timezone"].as_str().unwrap().parse().unwrap(),
                next_run: next,
                eligible: true,
                manual: job.get("manual_run_at").is_some(),
                catch_up: job["catch_up"].as_bool().unwrap(),
                effective_grace_seconds: fixture["grace"].as_u64().unwrap(),
            },
        );
        let due = fixture["due"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str() == Some(id));
        let stored = DateTime::parse_from_rfc3339(fixture["stored"][id].as_str().unwrap()).unwrap();
        let advance = (stored != next).then_some(stored);
        let expected = if next > now {
            DuePlan::Future
        } else if due {
            DuePlan::Due {
                provisional_next: advance,
            }
        } else {
            DuePlan::Missed {
                provisional_next: advance,
            }
        };
        assert_eq!(actual, expected, "{id}");
    }
}

#[test]
fn timezone_transition_and_recovery_are_explicit() {
    let now = DateTime::parse_from_rfc3339("2026-03-08T06:59:00+00:00").unwrap();
    let expr = CronExpression::parse("30 2 * * *").unwrap();
    let mut input = CronDueInput {
        expression: &expr,
        zone: "America/Toronto".parse().unwrap(),
        next_run: DateTime::parse_from_rfc3339("2026-03-07T02:30:00-05:00").unwrap(),
        eligible: true,
        manual: false,
        catch_up: false,
        effective_grace_seconds: 7200,
    };
    let plan = plan_cron_due(now, CronDueInput { ..input });
    let expected = DateTime::parse_from_rfc3339("2026-03-08T02:30:00-05:00").unwrap();
    assert_eq!(
        plan,
        DuePlan::Missed {
            provisional_next: Some(expected)
        }
    );
    if let DuePlan::Missed {
        provisional_next: Some(next),
    } = plan
    {
        assert_eq!(next.to_rfc3339(), "2026-03-08T02:30:00-05:00");
    }
    input.eligible = false;
    assert_eq!(plan_cron_due(now, input), DuePlan::Ineligible);
}

#[test]
fn failed_cron_advancement_requires_recovery() {
    let now = DateTime::parse_from_rfc3339("2030-05-01T00:00:00Z").unwrap();
    let expr = CronExpression::parse("0 0 31 4 *").unwrap();
    let input = CronDueInput {
        expression: &expr,
        zone: chrono_tz::UTC,
        next_run: DateTime::parse_from_rfc3339("2030-04-01T00:00:00Z").unwrap(),
        eligible: true,
        manual: false,
        catch_up: false,
        effective_grace_seconds: 120,
    };
    assert_eq!(plan_cron_due(now, input), DuePlan::NeedsRecovery);
}
