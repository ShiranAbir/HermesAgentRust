use std::io::{BufRead, Read};
use std::path::Path;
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

/// Answer each request with the next canned response and return every request body.
async fn scripted_provider(
    responses: Vec<Value>,
) -> (std::net::SocketAddr, tokio::task::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut requests = Vec::new();
        for response in responses {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0_u8; 4096];
            let header_end = loop {
                let read = stream.read(&mut chunk).await.unwrap();
                assert!(read > 0);
                bytes.extend_from_slice(&chunk[..read]);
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
                let read = stream.read(&mut chunk).await.unwrap();
                assert!(read > 0);
                bytes.extend_from_slice(&chunk[..read]);
            }
            requests.push(serde_json::from_slice(&bytes[header_end..]).unwrap());
            let body = response.to_string();
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).await.unwrap();
        }
        requests
    });
    (address, task)
}

fn start_gateway(state: &Path, provider: std::net::SocketAddr) -> (ChildGuard, String) {
    let profile = state.join("profiles/coder");
    std::fs::create_dir_all(profile.join("memories")).unwrap();
    std::fs::write(
        profile.join("config.yaml"),
        format!("model:\n  default: profile-model\n  base_url: http://{provider}/v1/\n"),
    )
    .unwrap();
    std::fs::write(profile.join("SOUL.md"), "Persona").unwrap();
    std::fs::write(profile.join("memories/MEMORY.md"), "Fact A").unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_hermes"));
    command.env_clear();
    #[cfg(windows)]
    for name in ["SystemRoot", "WINDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .env("API_SERVER_HOST", "127.0.0.1")
        .env("API_SERVER_PORT", "0")
        .env("API_SERVER_KEY", KEY)
        .env("HERMES_CHAT_COMPLETIONS_API_KEY", "provider-secret")
        .arg("--state-dir")
        .arg(state)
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
    (child, base)
}

fn answer(text: &str) -> Value {
    json!({"choices":[{"message":{"role":"assistant","content":text},"finish_reason":"stop"}]})
}

fn system(request: &Value) -> String {
    request["messages"][0]["content"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn send(
    client: &reqwest::Client,
    url: &str,
    session: Option<&str>,
    text: &str,
) -> reqwest::Response {
    let mut request = client.post(url).bearer_auth(KEY);
    if let Some(session) = session {
        request = request.header("X-Hermes-Session-Id", session);
    }
    request
        .json(&json!({"messages":[{"role":"user","content":text}]}))
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn each_session_keeps_the_memory_snapshot_it_started_with() {
    let arguments = json!({
        "target": "memory",
        "operations": [{"action": "add", "content": "Fact B"}]
    })
    .to_string();
    let call = json!({"choices":[{"finish_reason":"tool_calls","message":{
        "role":"assistant","content":null,"tool_calls":[
            {"id":"call_1","type":"function","function":{"name":"memory","arguments":arguments}}]}}]});
    let (address, task) =
        scripted_provider(vec![call, answer("Saved"), answer("B"), answer("A again")]).await;
    let state = tempdir().unwrap();
    let (_child, base) = start_gateway(state.path(), address);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let url = format!("{base}/v1/chat/completions");

    // Session A writes memory during its first turn.
    let first = send(&client, &url, None, "remember B").await;
    assert_eq!(first.status(), reqwest::StatusCode::OK);
    let session_a = first.headers()["X-Hermes-Session-Id"]
        .to_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        std::fs::read_to_string(state.path().join("profiles/coder/memories/MEMORY.md")).unwrap(),
        "Fact A\n\u{a7}\nFact B"
    );

    // A new session sees the write; resuming A keeps its original snapshot.
    let second = send(&client, &url, None, "new session").await;
    assert_eq!(second.status(), reqwest::StatusCode::OK);
    let resumed = send(&client, &url, Some(&session_a), "back in A").await;
    assert_eq!(resumed.status(), reqwest::StatusCode::OK);

    let requests = task.await.unwrap();
    for index in [0, 1, 3] {
        let prompt = system(&requests[index]);
        assert!(prompt.contains("Fact A"), "{index}: {prompt}");
        assert!(!prompt.contains("Fact B"), "{index}: {prompt}");
    }
    let prompt_b = system(&requests[2]);
    assert!(
        prompt_b.contains("Fact A") && prompt_b.contains("Fact B"),
        "{prompt_b}"
    );
}

#[tokio::test]
async fn a_resumed_session_reuses_its_stored_prompt_and_appends_request_system_text() {
    let (address, task) =
        scripted_provider(vec![answer("one"), answer("two"), answer("three")]).await;
    let state = tempdir().unwrap();
    let (_child, base) = start_gateway(state.path(), address);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let url = format!("{base}/v1/chat/completions");
    let first = send(&client, &url, None, "hello").await;
    assert_eq!(first.status(), reqwest::StatusCode::OK);
    let session = first.headers()["X-Hermes-Session-Id"]
        .to_str()
        .unwrap()
        .to_owned();

    // Neither a persona edit nor a memory edit reaches the resumed session.
    let profile = state.path().join("profiles/coder");
    std::fs::write(profile.join("SOUL.md"), "Different persona").unwrap();
    std::fs::write(profile.join("memories/MEMORY.md"), "Fact Z").unwrap();
    let second = send(&client, &url, Some(&session), "again").await;
    assert_eq!(second.status(), reqwest::StatusCode::OK);
    let third = client
        .post(&url)
        .bearer_auth(KEY)
        .header("X-Hermes-Session-Id", &session)
        .json(&json!({"messages":[
            {"role":"system","content":"Request rule"},
            {"role":"user","content":"third"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(third.status(), reqwest::StatusCode::OK);

    let requests = task.await.unwrap();
    let original = system(&requests[0]);
    assert!(original.starts_with("Persona") && original.contains("Fact A"));
    assert_eq!(system(&requests[1]), original);
    assert_eq!(system(&requests[2]), format!("{original}\n\nRequest rule"));
}
