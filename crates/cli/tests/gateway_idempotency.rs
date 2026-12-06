#![forbid(unsafe_code)]

use std::io::{BufRead, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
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

/// A provider that counts requests, waits `delay` before answering, and fails the first
/// `failures` requests with a 500.
async fn provider(delay: Duration, failures: usize) -> (std::net::SocketAddr, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let seen = Arc::clone(&seen);
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                let mut chunk = [0_u8; 4096];
                let header_end = loop {
                    let Ok(read) = stream.read(&mut chunk).await else {
                        return;
                    };
                    if read == 0 {
                        return;
                    }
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
                let number = seen.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(delay).await;
                let (status, body) = if number < failures {
                    ("500 Internal Server Error", json!({"error":"down"}))
                } else {
                    (
                        "200 OK",
                        json!({"choices":[{"message":{"role":"assistant","content":format!("Answer {number}")},"finish_reason":"stop"}]}),
                    )
                };
                let body = body.to_string();
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });
    (address, count)
}

fn start_gateway(state: &Path, provider: std::net::SocketAddr) -> (ChildGuard, String) {
    let profile = state.join("profiles/coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(
        profile.join("config.yaml"),
        format!(
            "model:\n  default: profile-model\n  base_url: http://{provider}/v1/\nplatform_toolsets:\n  api_server: []\n"
        ),
    )
    .unwrap();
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

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .unwrap()
}

fn request(
    client: &reqwest::Client,
    base: &str,
    prompt: &str,
    headers: &[(&str, &str)],
) -> reqwest::RequestBuilder {
    let mut builder = client
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(KEY)
        .json(&json!({"messages":[{"role":"user","content":prompt}]}));
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    builder
}

async fn content(response: reqwest::Response) -> String {
    let status = response.status();
    let body: Value = response.json().await.unwrap();
    body["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or_else(|| panic!("no content in {status} response: {body}"))
        .to_owned()
}

#[tokio::test]
async fn same_key_and_body_replays_while_other_bodies_recompute() {
    let (address, count) = provider(Duration::ZERO, 0).await;
    let state = tempdir().unwrap();
    let (_child, base) = start_gateway(state.path(), address);
    let client = client();
    let keyed = [("Idempotency-Key", "retry-1")];

    let first = request(&client, &base, "Hello", &keyed)
        .send()
        .await
        .unwrap();
    let first_session = first.headers()["X-Hermes-Session-Id"].clone();
    assert_eq!(content(first).await, "Answer 0");
    let replay = request(&client, &base, "Hello", &keyed)
        .send()
        .await
        .unwrap();
    assert_eq!(replay.status(), reqwest::StatusCode::OK);
    assert_eq!(replay.headers()["X-Hermes-Session-Id"], first_session);
    assert_eq!(content(replay).await, "Answer 0");
    assert_eq!(count.load(Ordering::SeqCst), 1);

    // A different body under the same key is not a conflict: it runs and takes the slot.
    let other = request(&client, &base, "Other", &keyed)
        .send()
        .await
        .unwrap();
    assert_eq!(other.status(), reqwest::StatusCode::OK);
    assert_eq!(content(other).await, "Answer 1");
    let again = request(&client, &base, "Other", &keyed)
        .send()
        .await
        .unwrap();
    assert_eq!(content(again).await, "Answer 1");
    let original = request(&client, &base, "Hello", &keyed)
        .send()
        .await
        .unwrap();
    assert_eq!(content(original).await, "Answer 2");
    assert_eq!(count.load(Ordering::SeqCst), 3);

    // Fields outside the fingerprint do not change it.
    let extra = client
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(KEY)
        .header("Idempotency-Key", "retry-1")
        .json(&json!({"messages":[{"role":"user","content":"Hello"}],"user":"someone"}))
        .send()
        .await
        .unwrap();
    assert_eq!(content(extra).await, "Answer 2");

    // Keys are distinct, absent keys never cache, and an empty key counts as absent.
    let distinct = request(&client, &base, "Hello", &[("Idempotency-Key", "retry-2")])
        .send()
        .await
        .unwrap();
    assert_eq!(content(distinct).await, "Answer 3");
    for expected in ["Answer 4", "Answer 5"] {
        let plain = request(&client, &base, "Hello", &[]).send().await.unwrap();
        assert_eq!(content(plain).await, expected);
    }
    let blank = request(&client, &base, "Hello", &[("Idempotency-Key", "")])
        .send()
        .await
        .unwrap();
    assert_eq!(content(blank).await, "Answer 6");
    assert_eq!(count.load(Ordering::SeqCst), 7);
}

#[tokio::test]
async fn concurrent_duplicates_share_one_provider_call() {
    let (address, count) = provider(Duration::from_millis(500), 0).await;
    let state = tempdir().unwrap();
    let (_child, base) = start_gateway(state.path(), address);
    let client = client();
    let keyed = [("Idempotency-Key", "burst")];

    let sends = (0..5).map(|_| request(&client, &base, "Hello", &keyed).send());
    let responses = futures_join(sends).await;
    let mut bodies = Vec::new();
    for response in responses {
        let response = response.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        bodies.push(content(response).await);
    }
    assert_eq!(bodies, vec!["Answer 0"; 5]);
    assert_eq!(count.load(Ordering::SeqCst), 1);

    // A concurrent request with another body under the same key runs on its own.
    let first = request(&client, &base, "Other", &keyed).send();
    let second = request(&client, &base, "Third", &keyed).send();
    let (first, second) = tokio::join!(first, second);
    let mut answers = vec![
        content(first.unwrap()).await,
        content(second.unwrap()).await,
    ];
    answers.sort();
    assert_eq!(answers, ["Answer 1", "Answer 2"]);
    assert_eq!(count.load(Ordering::SeqCst), 3);
}

async fn futures_join<F: std::future::Future + Send + 'static>(
    futures: impl Iterator<Item = F>,
) -> Vec<F::Output>
where
    F::Output: Send + 'static,
{
    let handles: Vec<_> = futures.map(tokio::spawn).collect();
    let mut outputs = Vec::new();
    for handle in handles {
        outputs.push(handle.await.unwrap());
    }
    outputs
}

#[tokio::test]
async fn failed_runs_are_not_cached() {
    let (address, count) = provider(Duration::ZERO, 1).await;
    let state = tempdir().unwrap();
    let (_child, base) = start_gateway(state.path(), address);
    let client = client();
    let keyed = [("Idempotency-Key", "flaky")];

    let failed = request(&client, &base, "Hello", &keyed)
        .send()
        .await
        .unwrap();
    assert_eq!(failed.status(), reqwest::StatusCode::BAD_GATEWAY);
    let retried = request(&client, &base, "Hello", &keyed)
        .send()
        .await
        .unwrap();
    assert_eq!(retried.status(), reqwest::StatusCode::OK);
    assert_eq!(content(retried).await, "Answer 1");
    assert_eq!(count.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn streamed_requests_do_not_use_the_idempotency_cache() {
    let (address, count) = provider(Duration::ZERO, 0).await;
    let state = tempdir().unwrap();
    let (_child, base) = start_gateway(state.path(), address);
    let client = client();
    for _ in 0..2 {
        let response = client
            .post(format!("{base}/v1/chat/completions"))
            .bearer_auth(KEY)
            .header("Idempotency-Key", "streamed")
            .json(&json!({"stream":true,"messages":[{"role":"user","content":"Hello"}]}))
            .send()
            .await
            .unwrap();
        let _ = response.bytes().await;
    }
    assert_eq!(count.load(Ordering::SeqCst), 2);
    // A buffered request with the same key is unaffected by the streamed ones.
    let buffered = request(&client, &base, "Hello", &[("Idempotency-Key", "streamed")])
        .send()
        .await
        .unwrap();
    assert_eq!(buffered.status(), reqwest::StatusCode::OK);
    assert_eq!(count.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn session_key_is_validated_echoed_and_independent_of_the_session_id() {
    let (address, _count) = provider(Duration::ZERO, 0).await;
    let state = tempdir().unwrap();
    let (_child, base) = start_gateway(state.path(), address);
    let client = client();

    let plain = request(&client, &base, "Hello", &[]).send().await.unwrap();
    assert!(plain.headers().get("X-Hermes-Session-Key").is_none());
    let plain_session = plain.headers()["X-Hermes-Session-Id"].clone();

    let keyed = request(
        &client,
        &base,
        "Hello",
        &[("X-Hermes-Session-Key", "  channel-7 ")],
    )
    .send()
    .await
    .unwrap();
    assert_eq!(keyed.headers()["X-Hermes-Session-Key"], "channel-7");
    // The key does not select the session: the implicit ID is unchanged.
    assert_eq!(keyed.headers()["X-Hermes-Session-Id"], plain_session);

    // An explicit session ID and a key are independent headers.
    let both = request(
        &client,
        &base,
        "Again",
        &[
            ("X-Hermes-Session-Key", "channel-7"),
            ("X-Hermes-Session-Id", plain_session.to_str().unwrap()),
        ],
    )
    .send()
    .await
    .unwrap();
    assert_eq!(both.headers()["X-Hermes-Session-Key"], "channel-7");
    assert_eq!(both.headers()["X-Hermes-Session-Id"], plain_session);

    // A blank key is absent.
    let blank = request(&client, &base, "Hello", &[("X-Hermes-Session-Key", "   ")])
        .send()
        .await
        .unwrap();
    assert!(blank.headers().get("X-Hermes-Session-Key").is_none());

    // The 256 character limit counts characters.
    let longest = "k".repeat(256);
    let ok = request(
        &client,
        &base,
        "Hello",
        &[("X-Hermes-Session-Key", &longest)],
    )
    .send()
    .await
    .unwrap();
    assert_eq!(ok.status(), reqwest::StatusCode::OK);
    let too_long = "k".repeat(257);
    let rejected = request(
        &client,
        &base,
        "Hello",
        &[("X-Hermes-Session-Key", &too_long)],
    )
    .send()
    .await
    .unwrap();
    assert_eq!(rejected.status(), reqwest::StatusCode::BAD_REQUEST);
    let body: Value = rejected.json().await.unwrap();
    assert_eq!(
        body,
        json!({"error":{"message":"Session key too long","type":"invalid_request_error"}})
    );

    // The key is checked before the session ID, which here does not exist.
    let order = request(
        &client,
        &base,
        "Hello",
        &[
            ("X-Hermes-Session-Key", &too_long),
            ("X-Hermes-Session-Id", "api-0000000000000000"),
        ],
    )
    .send()
    .await
    .unwrap();
    assert_eq!(order.status(), reqwest::StatusCode::BAD_REQUEST);

    // Streams echo the key too.
    let streamed = client
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(KEY)
        .header("X-Hermes-Session-Key", "channel-7")
        .json(&json!({"stream":true,"messages":[{"role":"user","content":"Hello"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(streamed.headers()["X-Hermes-Session-Key"], "channel-7");
}
