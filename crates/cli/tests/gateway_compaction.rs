#![forbid(unsafe_code)]

use std::io::{BufRead, Read};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const KEY: &str = "synthetic-gateway-key-32-characters";

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Answer each connection with the next scripted body and return every request body.
async fn provider(
    replies: Vec<Value>,
) -> (std::net::SocketAddr, tokio::task::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut requests = Vec::new();
        for reply in replies {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0_u8; 8192];
            let header_end = loop {
                let count = stream.read(&mut chunk).await.unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&chunk[..count]);
                if let Some(index) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                    break index + 4;
                }
            };
            let headers = String::from_utf8_lossy(&bytes[..header_end]).to_ascii_lowercase();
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
            requests.push(serde_json::from_slice(&bytes[header_end..]).unwrap());
            let body = reply.to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
        requests
    });
    (address, task)
}

fn completion(text: &str) -> Value {
    json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":text}}]})
}

#[tokio::test]
async fn gateway_turn_summarizes_long_client_history_before_the_model_call() {
    let (address, task) = provider(vec![
        completion("## Historical Task Snapshot\nMODEL TASK GUESS\n\n## Goal\nGATEWAY SUMMARY"),
        completion("final answer"),
    ])
    .await;
    let state = tempdir().unwrap();
    let profile = state.path().join("profiles/coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(
        profile.join("config.yaml"),
        format!(
            "model:\n  default: profile-model\n  api_mode: chat_completions\n  base_url: http://{address}/v1/\n  context_length: 4000\ncompression:\n  protect_first_n: 1\n"
        ),
    )
    .unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_hermes"));
    command.env_clear();
    // Windows needs these to start a child process after the environment is cleared.
    for name in ["SystemRoot", "WINDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .env("API_SERVER_HOST", "127.0.0.1")
        .env("API_SERVER_PORT", "0")
        .env("API_SERVER_KEY", KEY)
        .env("HERMES_CHAT_COMPLETIONS_API_KEY", "provider-key")
        .arg("--state-dir")
        .arg(state.path())
        .args(["--profile", "coder", "gateway"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = ChildGuard(command.spawn().unwrap());
    let stdout = child.0.stdout.take().unwrap();
    let mut line = String::new();
    std::io::BufReader::new(stdout.take(512))
        .read_line(&mut line)
        .unwrap();
    let base = line
        .trim()
        .strip_prefix("Gateway API listening at ")
        .unwrap_or_else(|| panic!("unexpected gateway output {line:?}"))
        .to_owned();

    let filler = "lorem ipsum dolor sit amet ".repeat(65);
    let mut messages = Vec::new();
    for index in 0..24 {
        messages.push(json!({"role": "user", "content": format!("question {index}: {filler}")}));
        messages.push(json!({"role": "assistant", "content": format!("answer {index}: {filler}")}));
    }
    messages.push(json!({"role": "user", "content": "the latest question"}));
    let response = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .unwrap()
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(KEY)
        .json(&json!({"messages": messages}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let requests = task.await.unwrap();
    let summary = requests[0]["messages"].as_array().unwrap();
    assert!(
        summary[0]["content"]
            .as_str()
            .unwrap()
            .contains("summarization agent")
    );
    assert!(requests[0].get("tools").is_none());
    let model_call = requests[1]["messages"].as_array().unwrap();
    assert!(model_call.len() < messages.len());
    let compacted_request = requests[1].to_string();
    assert!(compacted_request.contains("GATEWAY SUMMARY"));
    assert!(compacted_request.contains("User asked (deterministic, from compacted turns)"));
    assert!(!compacted_request.contains("MODEL TASK GUESS"));
    assert_eq!(model_call.last().unwrap()["content"], "the latest question");
}
