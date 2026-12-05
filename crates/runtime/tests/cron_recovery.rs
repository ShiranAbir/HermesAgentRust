use chrono::{DateTime, Duration, FixedOffset, Utc};
use hermes_runtime::cron_planning::{
    MissingNextRunPlan, MissingNextRunSchedule, recover_missing_next_run,
};
use serde_json::Value;

fn time(value: &str) -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339(value).unwrap()
}

#[test]
fn normalized_missing_next_run_matches_pinned_recovery_fixtures() {
    let fixtures: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/cron_recovery.json")).unwrap();
    for fixture in fixtures {
        let now = time(fixture["now"].as_str().unwrap());
        let zone = fixture["zone"].as_str().unwrap().parse().unwrap();
        let schedule = match fixture["kind"].as_str().unwrap() {
            "once" => MissingNextRunSchedule::Once {
                run_at: time(fixture["run_at"].as_str().unwrap()),
                has_last_run: fixture["has_last_run"].as_bool().unwrap(),
            },
            "interval" => MissingNextRunSchedule::Interval {
                minutes: fixture["minutes"].as_i64().unwrap(),
            },
            other => panic!("unexpected fixture kind {other}"),
        };
        let actual = recover_missing_next_run(now, schedule, zone);
        match fixture["expected"].as_str() {
            Some(expected) => {
                let MissingNextRunPlan::Recover(proposed) = actual else {
                    panic!("{} should recover, got {actual:?}", fixture["kind"])
                };
                let expected = DateTime::parse_from_rfc3339(expected).unwrap();
                assert_eq!(proposed.with_timezone(&Utc), expected.with_timezone(&Utc));
                if fixture["kind"] == "interval" {
                    assert_eq!(proposed.to_rfc3339(), expected.to_rfc3339());
                }
            }
            None => assert_eq!(actual, MissingNextRunPlan::Skip),
        }
    }
}

#[test]
fn recovery_keeps_one_shot_limit_and_rejects_interval_overflow() {
    let now = time("2030-01-01T10:00:00Z");
    assert_eq!(
        recover_missing_next_run(
            now,
            MissingNextRunSchedule::Once {
                run_at: now - Duration::seconds(121),
                has_last_run: false,
            },
            chrono_tz::UTC,
        ),
        MissingNextRunPlan::Skip
    );
    assert_eq!(
        recover_missing_next_run(
            now,
            MissingNextRunSchedule::Interval { minutes: i64::MAX },
            chrono_tz::UTC,
        ),
        MissingNextRunPlan::Skip
    );
    let near_max = DateTime::<Utc>::MAX_UTC
        .checked_sub_signed(Duration::minutes(30))
        .unwrap()
        .with_timezone(&FixedOffset::east_opt(0).unwrap());
    assert_eq!(
        recover_missing_next_run(
            near_max,
            MissingNextRunSchedule::Interval { minutes: 10 },
            "Asia/Tokyo".parse().unwrap(),
        ),
        MissingNextRunPlan::Skip
    );
}
