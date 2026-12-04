#![forbid(unsafe_code)]

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use serde_json::{Value, json};
use tempfile::tempdir;

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}

fn hermes_command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hermes"));
    command.env_clear();
    #[cfg(windows)]
    for name in ["SystemRoot", "WINDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
}

fn stderr_tail(path: &Path) -> String {
    const MAX_DIAGNOSTIC_BYTES: u64 = 8 * 1024;
    let Ok(mut file) = std::fs::File::open(path) else {
        return "<stderr unavailable>".to_owned();
    };
    let Ok(length) = file.seek(SeekFrom::End(0)) else {
        return "<stderr unavailable>".to_owned();
    };
    let start = length.saturating_sub(MAX_DIAGNOSTIC_BYTES);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return "<stderr unavailable>".to_owned();
    }
    let mut bytes = Vec::new();
    if file
        .take(MAX_DIAGNOSTIC_BYTES)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return "<stderr unavailable>".to_owned();
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn wait_for_gateway_address(child: &mut Child, stderr_path: &Path) -> String {
    const STARTUP_TIMEOUT: Duration = Duration::from_secs(10);
    let stdout = child.stdout.take().expect("gateway stdout is piped");
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut line = String::new();
        let result = BufReader::new(stdout).read_line(&mut line);
        let _ = sender.send((result, line));
    });

    let (result, line) = match receiver.recv_timeout(STARTUP_TIMEOUT) {
        Ok(output) => output,
        Err(error) => {
            let status = match child.try_wait() {
                Ok(Some(status)) => status.to_string(),
                Ok(None) => {
                    let _ = child.kill();
                    child.wait().map_or_else(
                        |wait_error| wait_error.to_string(),
                        |status| status.to_string(),
                    )
                }
                Err(wait_error) => wait_error.to_string(),
            };
            panic!(
                "gateway emitted no listening address within {STARTUP_TIMEOUT:?} ({error}); status: {status}; stderr: {}",
                stderr_tail(stderr_path)
            );
        }
    };
    if let Err(error) = result {
        panic!(
            "failed reading gateway startup output: {error}; stderr: {}",
            stderr_tail(stderr_path)
        );
    }
    let Some(address) = line.trim().strip_prefix("Gateway API listening at ") else {
        let status = child
            .try_wait()
            .ok()
            .flatten()
            .map_or_else(|| "still running".to_owned(), |status| status.to_string());
        panic!(
            "gateway exited or emitted unexpected startup output ({line:?}); status: {status}; stderr: {}",
            stderr_tail(stderr_path)
        );
    };
    address.to_owned()
}

#[tokio::test]
async fn gateway_cli_serves_health_and_authenticated_profile_models_then_shuts_down() {
    const KEY: &str = "synthetic-gateway-key-32-characters";

    let state = tempdir().unwrap();
    let state_dir = state.path().canonicalize().unwrap();
    let profile = state_dir.join("profiles/coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("config.yaml"), "{}\n").unwrap();
    let stderr_path = state_dir.join("gateway.stderr");
    let stderr = std::fs::File::create(&stderr_path).unwrap();
    let mut child = ChildGuard(
        hermes_command()
            .env("API_SERVER_HOST", "127.0.0.1")
            .env("API_SERVER_PORT", "0")
            .env("API_SERVER_KEY", KEY)
            .arg("--state-dir")
            .arg(&state_dir)
            .arg("--profile")
            .arg("coder")
            .arg("gateway")
            .stdout(Stdio::piped())
            .stderr(Stdio::from(stderr))
            .spawn()
            .unwrap(),
    );
    let base = wait_for_gateway_address(&mut child.0, &stderr_path);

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

#[tokio::test]
async fn gateway_chat_completions_uses_profile_provider_and_commits_session() {
    const KEY: &str = "synthetic-gateway-key-32-characters";
    let provider = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let provider_addr = provider.local_addr().unwrap();
    let provider_task = tokio::spawn(async move {
        for (expected, answer) in [
            (
                json!([{"role":"user","content":"Say hello"}]),
                "Hello from provider",
            ),
            (
                json!([
                    {"role":"user","content":"Say hello"},
                    {"role":"assistant","content":"Hello from provider"},
                    {"role":"user","content":"Follow up"}
                ]),
                "Follow-up answer",
            ),
        ] {
            let (mut stream, _) = provider.accept().await.unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0_u8; 4096];
            let header_end;
            loop {
                let count = stream.read(&mut chunk).await.unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&chunk[..count]);
                if let Some(index) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                    header_end = index + 4;
                    break;
                }
            }
            let headers = String::from_utf8_lossy(&bytes[..header_end]).to_ascii_lowercase();
            assert!(headers.starts_with("post /v1/chat/completions "));
            assert!(headers.contains("authorization: bearer provider-secret"));
            let length = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap()
                .trim()
                .parse::<usize>()
                .unwrap();
            while bytes.len() < header_end + length {
                let count = stream.read(&mut chunk).await.unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&chunk[..count]);
            }
            let request: Value =
                serde_json::from_slice(&bytes[header_end..header_end + length]).unwrap();
            assert_eq!(request["model"], "profile-model");
            assert_eq!(request["messages"], expected);
            assert_eq!(request["stream"], false);
            assert!(request.get("tools").is_none());
            let body = serde_json::json!({"choices":[{"message":{"role":"assistant","content":answer},"finish_reason":"stop"}]}).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });

    let state = tempdir().unwrap();
    let state_dir = state.path().canonicalize().unwrap();
    let profile = state_dir.join("profiles/coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(
        profile.join("config.yaml"),
        format!("model:\n  default: profile-model\n  base_url: http://{provider_addr}/v1/\n"),
    )
    .unwrap();
    let stderr_path = state_dir.join("gateway.stderr");
    let stderr = std::fs::File::create(&stderr_path).unwrap();
    let mut child = ChildGuard(
        hermes_command()
            .env("API_SERVER_HOST", "127.0.0.1")
            .env("API_SERVER_PORT", "0")
            .env("API_SERVER_KEY", KEY)
            .env("HERMES_CHAT_COMPLETIONS_API_KEY", "provider-secret")
            .arg("--state-dir")
            .arg(&state_dir)
            .arg("--profile")
            .arg("coder")
            .arg("gateway")
            .stdout(Stdio::piped())
            .stderr(Stdio::from(stderr))
            .spawn()
            .unwrap(),
    );
    let base = wait_for_gateway_address(&mut child.0, &stderr_path);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let url = format!("{base}/v1/chat/completions");
    let unauthorized = client
        .post(&url)
        .header("X-Hermes-Session-Id", "missing-session")
        .json(&json!({"messages":[{"role":"user","content":"Say hello"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), reqwest::StatusCode::UNAUTHORIZED);
    assert!(!profile.join("sessions.sqlite3").exists());
    let invalid_id = client
        .post(&url)
        .bearer_auth(KEY)
        .header("X-Hermes-Session-Id", "../escape")
        .json(&json!({"messages":[{"role":"user","content":"Say hello"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(invalid_id.status(), reqwest::StatusCode::BAD_REQUEST);
    assert!(!profile.join("sessions.sqlite3").exists());
    let unknown_id = client
        .post(&url)
        .bearer_auth(KEY)
        .header("X-Hermes-Session-Id", "missing-session")
        .json(&json!({"messages":[{"role":"user","content":"Say hello"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(unknown_id.status(), reqwest::StatusCode::NOT_FOUND);
    let empty_db = rusqlite::Connection::open(profile.join("sessions.sqlite3")).unwrap();
    let empty_count: i64 = empty_db
        .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))
        .unwrap();
    assert_eq!(empty_count, 0);
    let streaming = client
        .post(&url)
        .bearer_auth(KEY)
        .json(&json!({
            "model":"profile-model",
            "messages":[{"role":"user","content":"Say hello"}],
            "stream":true
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(streaming.status(), reqwest::StatusCode::BAD_REQUEST);
    assert_eq!(
        streaming.json::<Value>().await.unwrap()["error"]["type"],
        "invalid_request_error"
    );
    let after_stream_count: i64 = empty_db
        .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))
        .unwrap();
    assert_eq!(after_stream_count, 0);
    let response = client
        .post(&url)
        .bearer_auth(KEY)
        .json(&json!({
            "model":"attacker-selected-model", "base_url":"http://127.0.0.1:1/", "tools":[{}],
            "messages":[{"role":"user","content":"Say hello"}], "stream":false
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let session_id = response
        .headers()
        .get("X-Hermes-Session-Id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["object"], "chat.completion");
    assert_eq!(body["model"], "attacker-selected-model");
    assert_eq!(
        body["choices"][0]["message"]["content"],
        "Hello from provider"
    );
    let continued = client
        .post(&url)
        .bearer_auth(KEY)
        .header("X-Hermes-Session-Id", &session_id)
        .json(&json!({"messages":[{"role":"user","content":"Follow up"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(continued.status(), reqwest::StatusCode::OK);
    assert_eq!(
        continued
            .headers()
            .get("X-Hermes-Session-Id")
            .unwrap()
            .to_str()
            .unwrap(),
        session_id
    );
    let continued_body: Value = continued.json().await.unwrap();
    assert_eq!(
        continued_body["choices"][0]["message"]["content"],
        "Follow-up answer"
    );
    provider_task.await.unwrap();
    let database = rusqlite::Connection::open(profile.join("sessions.sqlite3")).unwrap();
    let messages = database
        .prepare("SELECT payload FROM messages WHERE session_id = ?1 ORDER BY sequence")
        .unwrap()
        .query_map([&session_id], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let messages: Vec<Value> = messages
        .iter()
        .map(|value| serde_json::from_str(value).unwrap())
        .collect();
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[0]["content"], "Say hello");
    assert_eq!(messages[1]["content"], "Hello from provider");
    assert_eq!(messages[2]["content"], "Follow up");
    assert_eq!(messages[3]["content"], "Follow-up answer");
}

#[test]
fn gateway_cli_refuses_to_start_without_an_api_server_key() {
    let state = tempdir().unwrap();
    let output = hermes_command()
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
    let output = hermes_command()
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
