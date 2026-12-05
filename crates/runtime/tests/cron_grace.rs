use chrono::{DateTime, Duration};
use hermes_runtime::{
    cron_expression::{CronError, CronExpression},
    cron_planning::{CronDueInput, DuePlan, cron_grace_seconds, plan_cron_due},
};
use serde_json::Value;

fn time(value: &str) -> DateTime<chrono::FixedOffset> {
    DateTime::parse_from_rfc3339(value).unwrap()
}

#[test]
fn cron_grace_matches_pinned_cadence_fixtures() {
    let fixtures: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/cron_grace.json")).unwrap();
    for fixture in fixtures {
        let expression = CronExpression::parse(fixture["expr"].as_str().unwrap()).unwrap();
        let anchor = time(fixture["anchor"].as_str().unwrap());
        let zone = fixture["zone"].as_str().unwrap().parse().unwrap();
        let cadence = expression.cadence_seconds(anchor, zone);
        let actual = cron_grace_seconds(
            &expression,
            anchor,
            zone,
            fixture["override_seconds"].as_u64(),
        );
        if fixture["runtime_supported"].as_bool().unwrap() {
            assert_eq!(
                cadence.unwrap(),
                fixture["cadence_seconds"].as_i64(),
                "cadence for {} at {}",
                fixture["expr"],
                fixture["anchor"]
            );
            assert_eq!(
                actual.unwrap(),
                fixture["grace_seconds"].as_u64().unwrap(),
                "grace for {} at {}",
                fixture["expr"],
                fixture["anchor"]
            );
        } else {
            assert_eq!(cadence, Err(CronError::UnsupportedCadence));
            assert_eq!(actual, Err(CronError::UnsupportedCadence));
        }
    }
}

#[test]
fn computed_cron_grace_is_inclusive_at_its_boundary() {
    let expression = CronExpression::parse("*/5 * * * *").unwrap();
    let zone = chrono_tz::UTC;
    let anchor = time("2030-01-01T10:00:00Z");
    let grace = cron_grace_seconds(&expression, anchor, zone, None).unwrap();
    assert_eq!(grace, 150);

    let next_run = time("2030-01-01T10:00:00Z");
    let due = plan_cron_due(
        time("2030-01-01T10:02:30Z"),
        CronDueInput {
            expression: &expression,
            zone,
            next_run,
            eligible: true,
            manual: false,
            catch_up: false,
            effective_grace_seconds: grace,
        },
    );
    assert_eq!(
        due,
        DuePlan::Due {
            provisional_next: None
        }
    );

    let missed = plan_cron_due(
        time("2030-01-01T10:02:31Z"),
        CronDueInput {
            expression: &expression,
            zone,
            next_run,
            eligible: true,
            manual: false,
            catch_up: false,
            effective_grace_seconds: grace,
        },
    );
    assert_eq!(
        missed,
        DuePlan::Missed {
            provisional_next: Some(time("2030-01-01T10:05:00Z"))
        }
    );
    assert_eq!(
        time("2030-01-01T10:02:31Z") - next_run,
        Duration::seconds(151)
    );
}
