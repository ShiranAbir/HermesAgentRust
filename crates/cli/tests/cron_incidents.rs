use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use hermes_sqlite::{CronOutcome, SqliteCronClaims};
use tempfile::TempDir;

fn cli(state: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(state)
        .arg("--profile")
        .arg("coder")
        .args(arguments)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn seed(state: &Path) -> PathBuf {
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("config.yaml"), "{}\n").unwrap();
    profile
}

#[tokio::test]
async fn failed_runs_create_and_ack_incidents() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    let claims = SqliteCronClaims::open(profile.clone()).await.unwrap();
    let failed = claims
        .try_claim("job-1", "2026-12-08T10:00:00+00:00")
        .await
        .unwrap()
        .unwrap();
    claims.finish(&failed, CronOutcome::Failed).await.unwrap();
    let succeeded = claims
        .try_claim("job-2", "2026-12-08T11:00:00+00:00")
        .await
        .unwrap()
        .unwrap();
    claims
        .finish(&succeeded, CronOutcome::Succeeded)
        .await
        .unwrap();

    let output = cli(&state, &["cron", "incidents"]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert!(text.contains("job-1:2026-12-08T10:00:00+00:00"), "{text}");
    assert!(text.contains("detected"), "{text}");
    assert!(!text.contains("job-2"), "{text}");

    let json = cli(&state, &["cron", "incidents", "--json"]);
    assert!(json.status.success());
    let data: serde_json::Value = serde_json::from_str(stdout(&json).trim()).unwrap();
    assert_eq!(data.as_array().unwrap().len(), 1);
    assert_eq!(data[0]["job_id"], "job-1");
    assert_eq!(data[0]["state"], "detected");

    let id = "job-1:2026-12-08T10:00:00+00:00";
    let ack = cli(&state, &["cron", "incidents", "ack", id]);
    assert!(
        ack.status.success(),
        "{}",
        String::from_utf8_lossy(&ack.stderr)
    );
    assert!(stdout(&ack).contains("acknowledged (closed)"));

    let closed = stdout(&cli(&state, &["cron", "incidents", "--state", "closed"]));
    assert!(closed.contains("closed"), "{closed}");
    assert!(!closed.contains("detected"), "{closed}");

    let again = cli(&state, &["cron", "incidents", "ack", id]);
    assert!(again.status.success());
    assert!(stdout(&again).contains("not found or already closed"));
}

#[test]
fn empty_store_reports_no_incidents() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    seed(&state);
    let output = cli(&state, &["cron", "incidents"]);
    assert!(output.status.success());
    assert_eq!(stdout(&output), "No cron failure incidents recorded.\n");
    assert!(!state.join("profiles/coder/sessions.sqlite3").exists());
}
