use chrono::DateTime;
use hermes_runtime::cron_expression::{CronError, CronExpression};
use serde_json::Value;

#[test]
fn matches_pinned_python_reference() {
    let fixtures: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/cron_expression.json")).unwrap();
    for case in fixtures {
        let expr = case["expr"].as_str().unwrap();
        let base = DateTime::parse_from_rfc3339(case["base"].as_str().unwrap()).unwrap();
        let zone = case["zone"].as_str().unwrap().parse().unwrap();
        let actual = CronExpression::parse(expr).unwrap().next_after(base, zone);
        match case["expected"].as_str() {
            Some(expected) => assert_eq!(actual.unwrap().to_rfc3339(), expected, "{expr} {base}"),
            None => assert_eq!(actual.unwrap_err(), CronError::NoOccurrence, "{expr}"),
        }
    }
}

#[test]
fn rejects_unsupported_or_invalid_expressions() {
    for expr in [
        "@reboot",
        "@every 5m",
        "@minutely",
        "0 0 L * *",
        "0 0 * * MON#2",
        "0 0 * january *",
        "0 0 * * monday",
        "0 0 monday * *",
        "jan 0 * * *",
        "0 mon * * *",
        "* * * * * *",
        "0 0 * *",
        "*/0 * * * *",
        "0 0 32 * *",
        "0 0 * * 8",
        "0 0 * * 5-1",
        "0 0 * * 7/2",
        "0 0 * * 07/2",
        "*/+2 * * * *",
        "0 23/22 * * *",
        "0 0 * 12/3 *",
        "0 0 * * 6/2",
        "5-5 * * * *",
        "0 0 * * +1",
        "0 0 * * 1,,2",
    ] {
        assert_eq!(
            CronExpression::parse(expr).unwrap_err(),
            CronError::InvalidExpression,
            "{expr}"
        );
    }
}

#[test]
fn out_of_range_timezone_conversion_returns_error() {
    use chrono::{DateTime, FixedOffset, Utc};
    let base = DateTime::<Utc>::MAX_UTC.with_timezone(&FixedOffset::east_opt(0).unwrap());
    let zone = "Asia/Tokyo".parse().unwrap();
    assert_eq!(
        CronExpression::parse("* * * * *")
            .unwrap()
            .next_after(base, zone),
        Err(CronError::OutOfRange)
    );
}
