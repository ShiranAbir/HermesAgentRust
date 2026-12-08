use serde_json::json;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(root)
        .args(args)
        .output()
        .unwrap()
}
fn prepare(root: &Path, job: serde_json::Value) {
    fs::create_dir_all(root.join("cron")).unwrap();
    fs::write(
        root.join("cron/jobs.json"),
        json!({"jobs": [job]}).to_string(),
    )
    .unwrap();
    fs::write(
        root.join("fixture.json"),
        r#"[{"reply":{"type":"text","chunks":["done"]}}]"#,
    )
    .unwrap();
}
fn one_shot() -> serde_json::Value {
    json!({"id":"job", "prompt":"hello", "enabled":true, "schedule":{"kind":"once", "run_at":"2030-01-01T10:00:00Z"}, "next_run_at":"2030-01-01T12:00:00+02:00"})
}
#[test]
fn manual_turn_is_fenced_and_leaves_python_store_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    prepare(root, one_shot());
    let fixture = root.join("fixture.json");
    let run = || {
        cli(
            root,
            &[
                "cron",
                "run",
                "job",
                "--fixture",
                fixture.to_str().unwrap(),
                "--confirm-python-scheduler-stopped",
            ],
        )
    };
    let first = run();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&first.stdout), "done\n");
    assert!(!run().status.success());
    assert!(
        String::from_utf8_lossy(&cli(root, &["cron", "outcome", "job"]).stdout)
            .contains("outcome: succeeded")
    );
    let stored: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("cron/jobs.json")).unwrap()).unwrap();
    assert!(stored["jobs"][0]["last_run_at"].is_string(), "{stored}");
    assert_eq!(stored["jobs"][0]["state"], "completed");
    assert!(stored["jobs"][0]["next_run_at"].is_null(), "{stored}");
}
#[test]
fn unsupported_jobs_and_unconfirmed_runs_fail_before_claim() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut job = one_shot();
    job["script"] = json!("danger.sh");
    prepare(root, job);
    let fixture = root.join("fixture.json");
    let args = [
        "cron",
        "run",
        "job",
        "--fixture",
        fixture.to_str().unwrap(),
        "--confirm-python-scheduler-stopped",
    ];
    let output = cli(root, &args);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unsupported job field: script"));
    assert!(!root.join("sessions.sqlite3").exists());
    assert!(
        !cli(
            root,
            &["cron", "run", "job", "--fixture", fixture.to_str().unwrap()]
        )
        .status
        .success()
    );
}
#[test]
fn failed_turn_is_recorded_and_not_replayed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut job = one_shot();
    job["schedule"] = json!({"kind":"interval", "minutes":10});
    prepare(root, job);
    let fixture = root.join("fixture.json");
    fs::write(&fixture, "[]").unwrap();
    let args = [
        "cron",
        "run",
        "job",
        "--fixture",
        fixture.to_str().unwrap(),
        "--confirm-python-scheduler-stopped",
    ];
    assert!(!cli(root, &args).status.success());
    assert!(
        String::from_utf8_lossy(&cli(root, &["cron", "outcome", "job"]).stdout)
            .contains("outcome: failed")
    );
    assert!(!cli(root, &args).status.success());
}

#[tokio::test]
async fn recovery_requires_exact_token_and_stopped_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    prepare(root, one_shot());
    let store = hermes_sqlite::SqliteCronClaims::open(root.into())
        .await
        .unwrap();
    let claim = store
        .try_claim("job", "2030-01-01T10:00:00+00:00")
        .await
        .unwrap()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&cli(root, &["cron", "claim", "job"]).stdout)
            .contains(&claim.token)
    );
    assert!(
        !cli(
            root,
            &[
                "cron",
                "resolve",
                "job",
                "--token",
                &claim.token,
                "--outcome",
                "failed"
            ]
        )
        .status
        .success()
    );
    assert!(
        !cli(
            root,
            &[
                "cron",
                "resolve",
                "job",
                "--token",
                "wrong",
                "--outcome",
                "failed",
                "--confirm-stopped"
            ]
        )
        .status
        .success()
    );
    assert!(
        cli(
            root,
            &[
                "cron",
                "resolve",
                "job",
                "--token",
                &claim.token,
                "--outcome",
                "failed",
                "--confirm-stopped"
            ]
        )
        .status
        .success()
    );
    assert_eq!(
        store.outcome("job", &claim.occurrence).await.unwrap(),
        Some(hermes_sqlite::CronOutcome::Failed)
    );
}

#[test]
fn python_created_job_defaults_run_and_overrides_fail_closed() {
    // Generated by pinned cron.jobs.create_job("Fixture prompt", "every 10m").
    let stored: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/python_cron_job.json")).unwrap();
    let original = stored["jobs"][0].clone();
    let id = original["id"].as_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    prepare(root, original.clone());
    let fixture = root.join("fixture.json");
    let args = [
        "cron",
        "run",
        id,
        "--fixture",
        fixture.to_str().unwrap(),
        "--confirm-python-scheduler-stopped",
    ];
    let result = cli(root, &args);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    for (field, value) in [
        ("skills", json!(["shell"])),
        ("no_agent", json!(true)),
        ("deliver", json!("origin")),
        ("failure_streak", json!(-1)),
        ("state", json!("unexpected")),
        ("state", json!(42)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut job = original.clone();
        job[field] = value;
        prepare(root, job);
        let fixture = root.join("fixture.json");
        let result = cli(
            root,
            &[
                "cron",
                "run",
                id,
                "--fixture",
                fixture.to_str().unwrap(),
                "--confirm-python-scheduler-stopped",
            ],
        );
        assert!(!result.status.success(), "accepted {field}");
        assert!(
            !root.join("sessions.sqlite3").exists(),
            "claimed before rejecting {field}"
        );
    }
}

#[test]
fn numeric_cron_occurrence_is_verified_before_claim() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("config.yaml"), "timezone: UTC\n").unwrap();
    let mut job = one_shot();
    job["schedule"] = json!({"kind":"cron", "expr":"0 12 * * *"});
    job["next_run_at"] = json!("2030-01-01T12:00:00Z");
    prepare(root, job.clone());
    let fixture = root.join("fixture.json");
    let args = [
        "cron",
        "run",
        "job",
        "--fixture",
        fixture.to_str().unwrap(),
        "--confirm-python-scheduler-stopped",
    ];
    let run = cli(root, &args);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout), "done\n");

    for (expr, next_run, timezone) in [
        ("0 13 * * *", "2030-01-01T12:00:00Z", Some("UTC")),
        ("0 12 * * *", "2030-01-01T12:00:30Z", Some("UTC")),
        ("0 12 * * MON", "2030-01-01T12:00:00Z", Some("UTC")),
        ("0 12 * * *", "2030-01-01T12:00:00Z", None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        if timezone.is_some() {
            fs::write(root.join("config.yaml"), "timezone: UTC\n").unwrap();
        }
        let mut invalid = one_shot();
        invalid["schedule"] = json!({"kind":"cron", "expr":expr});
        invalid["next_run_at"] = json!(next_run);
        if let Some(timezone) = timezone {
            invalid["timezone"] = json!(timezone);
        }
        prepare(root, invalid);
        let fixture = root.join("fixture.json");
        let result = cli(
            root,
            &[
                "cron",
                "run",
                "job",
                "--fixture",
                fixture.to_str().unwrap(),
                "--confirm-python-scheduler-stopped",
            ],
        );
        assert!(!result.status.success());
        assert!(!root.join("sessions.sqlite3").exists());
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("config.yaml"), "timezone: UTC\n").unwrap();
    let mut malformed_zone = one_shot();
    malformed_zone["schedule"] = json!({"kind":"cron", "expr":"0 12 * * *"});
    malformed_zone["next_run_at"] = json!("2030-01-01T12:00:00Z");
    malformed_zone["timezone"] = json!(42);
    prepare(root, malformed_zone);
    let fixture = root.join("fixture.json");
    let result = cli(
        root,
        &[
            "cron",
            "run",
            "job",
            "--fixture",
            fixture.to_str().unwrap(),
            "--confirm-python-scheduler-stopped",
        ],
    );
    assert!(!result.status.success());
    assert!(!root.join("sessions.sqlite3").exists());

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut pinned = one_shot();
    pinned["schedule"] = json!({"kind":"cron", "expr":"0 9 * * 1-5"});
    pinned["timezone"] = json!("America/New_York");
    pinned["next_run_at"] = json!("2030-01-07T09:00:00-05:00");
    prepare(root, pinned);
    let fixture = root.join("fixture.json");
    let run = cli(
        root,
        &[
            "cron",
            "run",
            "job",
            "--fixture",
            fixture.to_str().unwrap(),
            "--confirm-python-scheduler-stopped",
        ],
    );
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
}

#[test]
fn prior_success_unbounded_cron_occurrence_runs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("config.yaml"), "timezone: UTC\n").unwrap();
    let mut job = one_shot();
    job["schedule"] = json!({"kind":"cron", "expr":"0 12 * * *"});
    job["next_run_at"] = json!("2030-01-02T12:00:00Z");
    job["last_run_at"] = json!("2030-01-01T12:00:00Z");
    job["repeat"] = json!({"times":null, "completed":2});
    prepare(root, job.clone());
    let fixture = root.join("fixture.json");
    let result = cli(
        root,
        &[
            "cron",
            "run",
            "job",
            "--fixture",
            fixture.to_str().unwrap(),
            "--confirm-python-scheduler-stopped",
        ],
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stored: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("cron/jobs.json")).unwrap()).unwrap();
    assert!(stored["jobs"][0]["last_run_at"].is_string(), "{stored}");
}

#[test]
fn status_can_inspect_historical_occurrence_and_disabled_job() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    prepare(root, one_shot());
    let fixture = root.join("fixture.json");
    assert!(
        cli(
            root,
            &[
                "cron",
                "run",
                "job",
                "--fixture",
                fixture.to_str().unwrap(),
                "--confirm-python-scheduler-stopped"
            ]
        )
        .status
        .success()
    );
    let mut disabled = one_shot();
    disabled["enabled"] = json!(false);
    prepare(root, disabled);
    assert!(
        String::from_utf8_lossy(&cli(root, &["cron", "outcome", "job"]).stdout)
            .contains("outcome: succeeded")
    );
    fs::remove_file(root.join("cron/jobs.json")).unwrap();
    let result = cli(
        root,
        &[
            "cron",
            "outcome",
            "job",
            "--occurrence",
            "2030-01-01T12:00:00+02:00",
        ],
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("outcome: succeeded"));
}

#[test]
fn session_setup_failure_releases_claim_before_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    prepare(root, one_shot());
    fs::write(root.join("locks"), "not a directory").unwrap();
    let fixture = root.join("fixture.json");
    let result = cli(
        root,
        &[
            "cron",
            "run",
            "job",
            "--fixture",
            fixture.to_str().unwrap(),
            "--confirm-python-scheduler-stopped",
        ],
    );
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("claim released"));
    let claim = cli(root, &["cron", "claim", "job"]);
    assert!(String::from_utf8_lossy(&claim.stdout).contains("No outstanding claim"));
    fs::remove_file(root.join("locks")).unwrap();
    assert!(
        cli(
            root,
            &[
                "cron",
                "run",
                "job",
                "--fixture",
                fixture.to_str().unwrap(),
                "--confirm-python-scheduler-stopped"
            ]
        )
        .status
        .success()
    );
}

#[test]
fn python_previously_successful_unbounded_interval_runs() {
    // Generated by create_job followed by mark_job_run(id, True) at the pinned revision.
    let stored: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/python_cron_prior_success.json")).unwrap();
    let original = stored["jobs"][0].clone();
    let id = original["id"].as_str().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    prepare(root, original.clone());
    let fixture = root.join("fixture.json");
    let output = cli(
        root,
        &[
            "cron",
            "run",
            id,
            "--fixture",
            fixture.to_str().unwrap(),
            "--confirm-python-scheduler-stopped",
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (field, value) in [
        ("last_status", json!("weird")),
        ("last_run_silent", json!(true)),
        ("repeat", json!({"times": 2, "completed": 2})),
        ("repeat", json!({"times": null, "completed": -1})),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut job = original.clone();
        job[field] = value;
        prepare(root, job);
        let fixture = root.join("fixture.json");
        let output = cli(
            root,
            &[
                "cron",
                "run",
                id,
                "--fixture",
                fixture.to_str().unwrap(),
                "--confirm-python-scheduler-stopped",
            ],
        );
        assert!(!output.status.success(), "accepted {field}");
        assert!(!root.join("sessions.sqlite3").exists());
    }
}

#[test]
fn cron_runs_write_agent_log_lines() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    prepare(root, one_shot());
    let fixture = root.join("fixture.json");
    let run = cli(
        root,
        &[
            "cron",
            "run",
            "job",
            "--fixture",
            fixture.to_str().unwrap(),
            "--confirm-python-scheduler-stopped",
        ],
    );
    assert!(run.status.success());
    let log = fs::read_to_string(root.join("logs/agent.log")).unwrap();
    assert!(log.contains("INFO cron session=job run started"), "{log}");
    assert!(log.contains("INFO cron session=job run committed"), "{log}");
}

#[test]
fn failed_cron_runs_log_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    prepare(root, one_shot());
    let fixture = root.join("fixture.json");
    fs::write(&fixture, "[]").unwrap();
    let run = cli(
        root,
        &[
            "cron",
            "run",
            "job",
            "--fixture",
            fixture.to_str().unwrap(),
            "--confirm-python-scheduler-stopped",
        ],
    );
    assert!(!run.status.success());
    let log = fs::read_to_string(root.join("logs/agent.log")).unwrap();
    assert!(log.contains("ERROR cron session=job run failed"), "{log}");
}

#[test]
fn runs_paused_jobs_and_jobs_without_next_run_at() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut job = one_shot();
    job["enabled"] = json!(false);
    job["state"] = json!("paused");
    job["paused_at"] = json!("2026-01-01T00:00:00Z");
    job["next_run_at"] = serde_json::Value::Null;
    prepare(root, job);
    let fixture = root.join("fixture.json");
    let output = cli(
        root,
        &[
            "cron",
            "run",
            "job",
            "--fixture",
            fixture.to_str().unwrap(),
            "--confirm-python-scheduler-stopped",
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "done\n");
    let stored: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("cron/jobs.json")).unwrap()).unwrap();
    assert!(stored["jobs"][0]["last_run_at"].is_string(), "{stored}");
    assert_eq!(stored["jobs"][0]["state"], "completed");
}
