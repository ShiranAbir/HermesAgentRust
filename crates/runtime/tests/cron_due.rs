use chrono::DateTime;
use hermes_runtime::cron_planning::{DueInput, DuePlan, Schedule, plan_due};
use serde_json::Value;

#[test]
fn persisted_fixture_agrees_with_pinned_due_scan() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/cron_due.json")).unwrap();
    let now = DateTime::parse_from_rfc3339(fixture["now"].as_str().unwrap()).unwrap();
    let mut due = Vec::new();
    for job in fixture["jobs"].as_array().unwrap() {
        let schedule = match job["schedule"]["kind"].as_str().unwrap() {
            "interval" => Schedule::Interval {
                minutes: job["schedule"]["minutes"].as_i64().unwrap(),
            },
            "once" => Schedule::Once,
            _ => unreachable!(),
        };
        let plan = plan_due(
            now,
            DueInput {
                schedule,
                next_run: DateTime::parse_from_rfc3339(job["next_run_at"].as_str().unwrap())
                    .unwrap(),
                eligible: job["enabled"].as_bool().unwrap(),
                manual: false,
                catch_up: job["catch_up"].as_bool().unwrap_or(false),
                grace_override_seconds: None,
                oneshot_grace_extended: false,
            },
        );
        match plan {
            DuePlan::Due { provisional_next } => {
                if job["id"] == "zero-interval" {
                    assert_eq!(
                        provisional_next.unwrap().to_rfc3339(),
                        fixture["zero_interval_next"].as_str().unwrap()
                    );
                }
                due.push(job["id"].as_str().unwrap());
            }
            DuePlan::Missed {
                provisional_next: Some(next),
            } => assert_eq!(
                next.to_rfc3339(),
                fixture["interval_next"].as_str().unwrap()
            ),
            other => panic!("unexpected plan: {other:?}"),
        }
    }
    assert_eq!(serde_json::to_value(due).unwrap(), fixture["due"]);
}
