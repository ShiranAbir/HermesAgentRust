#![forbid(unsafe_code)]

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::tempdir;

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

#[tokio::test]
async fn gateway_cli_serves_health_and_authenticated_profile_models_then_shuts_down() {
    const KEY: &str = "synthetic-gateway-key-32-characters";

    let state = tempdir().unwrap();
    let profile = state.path().join("profiles/coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("config.yaml"), "{}\n").unwrap();
    let mut child = ChildGuard(
        Command::new(env!("CARGO_BIN_EXE_hermes"))
            .env_clear()
            .env("API_SERVER_HOST", "127.0.0.1")
            .env("API_SERVER_PORT", "0")
            .env("API_SERVER_KEY", KEY)
            .arg("--state-dir")
            .arg(state.path())
            .arg("--profile")
            .arg("coder")
            .arg("gateway")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(child.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let base = line
        .trim()
        .strip_prefix("Gateway API listening at ")
        .expect("gateway prints its bound address");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    for path in ["/health", "/v1/health"] {
        let response = client.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["status"], "ok");
        assert_eq!(body["platform"], "hermes-agent");
        assert_eq!(body["version"], "unknown");
    }

    let models_url = format!("{base}/v1/models");
    let response = client.get(&models_url).send().await.unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["error"]["code"], "gateway_auth_failed");
    assert_eq!(
        body["error"]["message"],
        "Invalid gateway API key (API_SERVER_KEY)"
    );

    let response = client
        .get(&models_url)
        .bearer_auth("wrong-synthetic-gateway-key-xxxxxxxx")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);

    let response = client
        .get(&models_url)
        .bearer_auth(KEY)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["object"], "list");
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(body["data"][0]["id"], "coder");
    assert_eq!(body["data"][0]["root"], "coder");
    assert_eq!(body["data"][0]["parent"], Value::Null);
    assert_eq!(body["data"][0]["owned_by"], "hermes");
    assert_eq!(body["data"][0]["permission"], json!([]));
    assert!(body["data"][0]["created"].as_u64().is_some());

    #[cfg(unix)]
    {
        let status = Command::new("kill")
            .arg("-INT")
            .arg(child.0.id().to_string())
            .status()
            .unwrap();
        assert!(status.success());
        for _ in 0..50 {
            if let Some(status) = child.0.try_wait().unwrap() {
                assert!(status.success(), "gateway failed to shut down cleanly");
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("gateway did not stop after SIGINT");
    }
    #[cfg(not(unix))]
    {
        child.0.kill().unwrap();
        child.0.wait().unwrap();
    }
}

#[test]
fn gateway_cli_refuses_to_start_without_an_api_server_key() {
    let state = tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_hermes"))
        .env_clear()
        .arg("--state-dir")
        .arg(state.path())
        .arg("gateway")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("API_SERVER_KEY is required"));
}

#[test]
fn gateway_cli_refuses_the_long_placeholder_api_server_key() {
    let state = tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_hermes"))
        .env_clear()
        .env("API_SERVER_KEY", "your_api_server_secret_here")
        .arg("--state-dir")
        .arg(state.path())
        .arg("gateway")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("API_SERVER_KEY is required"));
    assert!(output.stdout.is_empty());
}
