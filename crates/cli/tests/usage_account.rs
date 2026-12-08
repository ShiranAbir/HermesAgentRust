#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::process::{Command, Output};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;

/// Answer one connection per scripted body and return each request path.
fn server(replies: Vec<Value>) -> (SocketAddr, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let task = thread::spawn(move || {
        let mut seen = Vec::new();
        for reply in replies {
            let started = Instant::now();
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && started.elapsed() < Duration::from_secs(30) =>
                    {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("expected request {}: {error}", seen.len() + 1),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(20)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0_u8; 8192];
            let header_end = loop {
                let count = stream.read(&mut chunk).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&chunk[..count]);
                if let Some(index) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                    break index + 4;
                }
            };
            let head = String::from_utf8_lossy(&bytes[..header_end]).into_owned();
            let path = head
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap()
                .to_owned();
            seen.push(path);
            let body = reply.to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        seen
    });
    (address, task)
}

fn cli(state: &Path, address: SocketAddr, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(state)
        .arg("--profile")
        .arg("coder")
        .args(arguments)
        .env("OPENROUTER_API_KEY", "test-key")
        .env("OPENROUTER_BASE_URL", format!("http://{address}/v1"))
        .output()
        .unwrap()
}

fn seed(state: &Path) {
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("config.yaml"), "{}\n").unwrap();
}

fn credits() -> Value {
    json!({"data": {"total_credits": 100.0, "total_usage": 37.5}})
}

fn key() -> Value {
    json!({"data": {
        "limit": 50.0, "limit_remaining": 12.5, "usage": 20.0,
        "usage_daily": 3.0, "usage_weekly": 10.0, "usage_monthly": 20.0,
        "limit_reset": "2026-01-01"
    }})
}

#[test]
fn account_usage_json_reports_openrouter_credits_and_quota() {
    let (address, task) = server(vec![credits(), key()]);
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    seed(&state);
    let output = cli(
        &state,
        address,
        &["usage", "--provider", "openrouter", "--json"],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: Value = serde_json::from_str(String::from_utf8_lossy(&output.stdout).trim()).unwrap();
    assert_eq!(data["provider"], "openrouter");
    assert_eq!(data["source"], "credits_api");
    assert_eq!(data["windows"][0]["label"], "API key quota");
    assert_eq!(data["windows"][0]["used_percent"], 75.0);
    assert!(
        data["details"][0]
            .as_str()
            .unwrap()
            .contains("Credits balance: $62.50"),
        "{data}"
    );
    assert!(
        data["details"][1]
            .as_str()
            .unwrap()
            .contains("API key usage: $20.00"),
        "{data}"
    );
    assert_eq!(task.join().unwrap(), ["/v1/credits", "/v1/key"]);
}

#[test]
fn account_usage_human_block_shows_remaining_percent_and_reset() {
    let (address, task) = server(vec![credits(), key()]);
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    seed(&state);
    let output = cli(&state, address, &["usage", "--provider", "openrouter"]);
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("Provider: openrouter"), "{text}");
    assert!(
        text.contains("API key quota: 25% remaining (75% used)"),
        "{text}"
    );
    assert!(text.contains("Credits balance: $62.50"), "{text}");
    assert!(text.contains("API key usage: $20.00 total"), "{text}");
    task.join().unwrap();
}

#[test]
fn account_usage_exits_one_without_a_credential() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    seed(&state);
    let output = Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(&state)
        .arg("--profile")
        .arg("coder")
        .args(["usage", "--provider", "openrouter"])
        .env_remove("OPENROUTER_API_KEY")
        .env_remove("OPENROUTER_BASE_URL")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("no credential is configured"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn account_usage_names_an_unsupported_provider() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    seed(&state);
    let output = cli(
        &state,
        "127.0.0.1:1".parse().unwrap(),
        &["usage", "--provider", "zai"],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("the provider has no usage endpoint"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
