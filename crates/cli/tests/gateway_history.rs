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

struct Reply {
    status: u16,
    content_type: &'static str,
    body: String,
}

fn sse(frames: &[Value]) -> String {
    frames
        .iter()
        .map(|frame| format!("data: {frame}\n\n"))
        .collect()
}

/// Serve one scripted reply per connection, discarding each request body.
async fn provider(replies: Vec<Reply>) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        for reply in replies {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0_u8; 4096];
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
            let response = format!(
                "HTTP/1.1 {} X\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.status,
                reply.content_type,
                reply.body.len(),
                reply.body
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (address, task)
}

fn start_gateway(
    state: &Path,
    mode: &str,
    provider: std::net::SocketAddr,
    credential: (&str, &str),
) -> (ChildGuard, String) {
    let profile = state.join("profiles/coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(
        profile.join("config.yaml"),
        format!(
            "model:\n  default: profile-model\n  api_mode: {mode}\n  base_url: http://{provider}/v1/\n"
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
        .env(credential.0, credential.1)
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

fn history(state: &Path) -> Vec<(String, Value)> {
    let database =
        rusqlite::Connection::open(state.join("profiles/coder/sessions.sqlite3")).unwrap();
    let mut statement = database
        .prepare("SELECT session_id, payload FROM messages ORDER BY sequence")
        .unwrap();
    statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .unwrap()
        .map(|row| {
            let (id, payload) = row.unwrap();
            (id, serde_json::from_str(&payload).unwrap())
        })
        .collect()
}

struct Case {
    mode: &'static str,
    credential: (&'static str, &'static str),
    buffered_ok: String,
    truncated: String,
    complete: String,
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            mode: "chat_completions",
            credential: ("HERMES_CHAT_COMPLETIONS_API_KEY", "provider-secret"),
            buffered_ok: json!({"choices":[{"message":{"role":"assistant","content":"Answer"},"finish_reason":"stop"}]})
                .to_string(),
            truncated: format!(
                "{}data: not-json\n\n",
                sse(&[json!({"choices":[{"index":0,"delta":{"content":"Par"},"finish_reason":null}]})])
            ),
            complete: sse(&[
                json!({"choices":[{"index":0,"delta":{"content":"Ans"},"finish_reason":null}]}),
                json!({"choices":[{"index":0,"delta":{"content":"wer"},"finish_reason":null}]}),
                json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
            ]) + "data: [DONE]\n\n",
        },
        Case {
            mode: "anthropic_messages",
            credential: ("HERMES_ANTHROPIC_MESSAGES_API_KEY", "provider-secret"),
            buffered_ok: String::new(),
            truncated: sse(&[
                json!({"type":"message_start","message":{"role":"assistant","usage":{"input_tokens":1}}}),
                json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Par"}}),
            ]),
            complete: sse(&[
                json!({"type":"message_start","message":{"role":"assistant","usage":{"input_tokens":1}}}),
                json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Ans"}}),
                json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"wer"}}),
                json!({"type":"content_block_stop","index":0}),
                json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}),
                json!({"type":"message_stop"}),
            ]),
        },
        Case {
            mode: "codex_responses",
            credential: ("HERMES_RESPONSES_API_KEY", "provider-secret"),
            buffered_ok: String::new(),
            truncated: sse(&[json!({"type":"response.output_text.delta","delta":"Par"})]),
            complete: sse(&[
                json!({"type":"response.output_text.delta","delta":"Ans"}),
                json!({"type":"response.output_text.delta","delta":"wer"}),
                json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Answer"}]}],"usage":{"input_tokens":1,"output_tokens":2}}}),
            ]),
        },
    ]
}

#[tokio::test]
async fn fresh_streamed_requests_keep_user_on_failure_and_store_user_reply_on_success() {
    for case in cases() {
        let (address, task) = provider(vec![
            Reply {
                status: 200,
                content_type: "text/event-stream",
                body: case.truncated.clone(),
            },
            Reply {
                status: 200,
                content_type: "text/event-stream",
                body: case.complete.clone(),
            },
        ])
        .await;
        let state = tempdir().unwrap();
        let (_child, base) = start_gateway(state.path(), case.mode, address, case.credential);
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap();
        let url = format!("{base}/v1/chat/completions");
        let body = json!({"stream":true,"messages":[{"role":"user","content":"Hello"}]});

        let failed = client
            .post(&url)
            .bearer_auth(KEY)
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(failed.status(), reqwest::StatusCode::OK, "{}", case.mode);
        let text = failed.text().await.unwrap();
        assert!(
            text.contains("\"finish_reason\":\"error\""),
            "{}: {text}",
            case.mode
        );
        let rows = history(state.path());
        assert_eq!(rows.len(), 1, "{} {rows:?}", case.mode);
        assert_eq!(rows[0].1["role"], "user");
        assert_eq!(rows[0].1["content"], "Hello");
        assert!(
            !rows.iter().any(|(_, m)| m["role"] == "assistant"),
            "{} stored a partial reply",
            case.mode
        );

        let done = client
            .post(&url)
            .bearer_auth(KEY)
            .json(&body)
            .send()
            .await
            .unwrap();
        let session = done.headers()["X-Hermes-Session-Id"]
            .to_str()
            .unwrap()
            .to_owned();
        let text = done.text().await.unwrap();
        assert!(
            text.contains("\"finish_reason\":\"stop\""),
            "{}: {text}",
            case.mode
        );
        let rows = history(state.path());
        let mine: Vec<_> = rows.iter().filter(|(id, _)| *id == session).collect();
        // The retry derives the failed turn's session ID and appends to it, so the
        // pinned chat route's user row is written again before the reply.
        assert_eq!(session, rows[0].0, "{}", case.mode);
        assert_eq!(mine.len(), 3, "{} {rows:?}", case.mode);
        assert_eq!(mine[0].1["role"], "user");
        assert_eq!(mine[1].1["role"], "user");
        assert_eq!(mine[1].1["content"], "Hello");
        assert_eq!(mine[2].1["role"], "assistant");
        assert_eq!(mine[2].1["content"], "Answer");
        task.await.unwrap();
    }
}

#[tokio::test]
async fn fresh_buffered_request_keeps_user_on_provider_failure_then_stores_pair() {
    let case = cases().remove(0);
    let (address, task) = provider(vec![
        Reply {
            status: 500,
            content_type: "application/json",
            body: "{}".to_owned(),
        },
        Reply {
            status: 200,
            content_type: "application/json",
            body: case.buffered_ok,
        },
    ])
    .await;
    let state = tempdir().unwrap();
    let (_child, base) = start_gateway(state.path(), case.mode, address, case.credential);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let url = format!("{base}/v1/chat/completions");
    let body = json!({"messages":[{"role":"user","content":"Hello"}]});

    let failed = client
        .post(&url)
        .bearer_auth(KEY)
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(failed.status(), reqwest::StatusCode::BAD_GATEWAY);
    let rows = history(state.path());
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].1["role"], "user");
    assert_eq!(rows[0].1["content"], "Hello");

    let done = client
        .post(&url)
        .bearer_auth(KEY)
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(done.status(), reqwest::StatusCode::OK);
    let session = done.headers()["X-Hermes-Session-Id"]
        .to_str()
        .unwrap()
        .to_owned();
    let rows = history(state.path());
    let mine: Vec<_> = rows.iter().filter(|(id, _)| *id == session).collect();
    assert_eq!(mine.len(), 3, "{rows:?}");
    assert_eq!(session, rows[0].0);
    assert_eq!(mine[1].1["role"], "user");
    assert_eq!(mine[2].1["role"], "assistant");
    assert_eq!(mine[2].1["content"], "Answer");
    task.await.unwrap();
}
