#![forbid(unsafe_code)]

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
    content_type: &'static str,
    body: String,
}

fn json_reply(body: Value) -> Reply {
    Reply {
        content_type: "application/json",
        body: body.to_string(),
    }
}

fn sse(frames: &[Value]) -> String {
    frames
        .iter()
        .map(|frame| format!("data: {frame}\n\n"))
        .chain(std::iter::once("data: [DONE]\n\n".to_owned()))
        .collect()
}

/// Serve scripted replies in order and return each request body.
async fn provider(
    replies: Vec<Reply>,
) -> (std::net::SocketAddr, tokio::task::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let mut requests = Vec::new();
        for reply in replies {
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
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.content_type,
                reply.body.len(),
                reply.body
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
        requests
    });
    (address, task)
}

fn start_gateway(
    state: &Path,
    workspace: &Path,
    config_tail: &str,
    mode: &str,
    credential: (&str, &str),
    provider: std::net::SocketAddr,
) -> (ChildGuard, String) {
    let profile = state.join("profiles/coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(
        profile.join("config.yaml"),
        format!(
            "model:\n  default: profile-model\n  api_mode: {mode}\n  base_url: http://{provider}/v1/\n{config_tail}"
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
        .current_dir(workspace)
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

/// `(role, payload)` of every stored row in order.
fn stored(state: &Path) -> Vec<(String, Value)> {
    let database =
        rusqlite::Connection::open(state.join("profiles/coder/sessions.sqlite3")).unwrap();
    let mut statement = database
        .prepare("SELECT payload FROM messages ORDER BY sequence")
        .unwrap();
    statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|payload| {
            let payload: Value = serde_json::from_str(&payload.unwrap()).unwrap();
            (payload["role"].as_str().unwrap().to_owned(), payload)
        })
        .collect()
}

struct Mode {
    name: &'static str,
    credential: (&'static str, &'static str),
}

const MODES: [Mode; 3] = [
    Mode {
        name: "chat_completions",
        credential: ("HERMES_CHAT_COMPLETIONS_API_KEY", "provider-secret"),
    },
    Mode {
        name: "anthropic_messages",
        credential: ("HERMES_ANTHROPIC_MESSAGES_API_KEY", "provider-secret"),
    },
    Mode {
        name: "codex_responses",
        credential: ("HERMES_RESPONSES_API_KEY", "provider-secret"),
    },
];

fn tool_call(mode: &str, name: &str, arguments: &Value) -> Reply {
    json_reply(match mode {
        "chat_completions" => json!({"choices":[{"message":{"role":"assistant","content":null,
            "tool_calls":[{"id":"call_1","type":"function",
                "function":{"name":name,"arguments":arguments.to_string()}}]},
            "finish_reason":"tool_calls"}]}),
        "anthropic_messages" => json!({"role":"assistant","stop_reason":"tool_use","content":[
            {"type":"tool_use","id":"call_1","name":name,"input":arguments}]}),
        _ => json!({"status":"completed","output":[
            {"type":"function_call","status":"completed","call_id":"call_1","name":name,
             "arguments":arguments.to_string()}]}),
    })
}

fn final_text(mode: &str, text: &str) -> Reply {
    json_reply(match mode {
        "chat_completions" => {
            json!({"choices":[{"message":{"role":"assistant","content":text},"finish_reason":"stop"}]})
        }
        "anthropic_messages" => json!({"role":"assistant","stop_reason":"end_turn",
            "content":[{"type":"text","text":text}]}),
        _ => json!({"status":"completed","output":[
            {"type":"message","role":"assistant","content":[{"type":"output_text","text":text}]}]}),
    })
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .unwrap()
}

#[tokio::test]
async fn buffered_turn_runs_the_tool_and_returns_the_final_text_in_every_mode() {
    for mode in MODES {
        let workspace = tempdir().unwrap();
        std::fs::write(workspace.path().join("note.txt"), "needle contents\n").unwrap();
        let (address, task) = provider(vec![
            tool_call(mode.name, "read_file", &json!({"path": "note.txt"})),
            final_text(mode.name, "The file says needle."),
        ])
        .await;
        let state = tempdir().unwrap();
        let (_child, base) = start_gateway(
            state.path(),
            workspace.path(),
            "",
            mode.name,
            mode.credential,
            address,
        );
        let response = client()
            .post(format!("{base}/v1/chat/completions"))
            .bearer_auth(KEY)
            .json(&json!({"messages":[{"role":"user","content":"Read the note"}]}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK, "{}", mode.name);
        let body: Value = response.json().await.unwrap();
        assert_eq!(
            body["choices"][0]["message"]["content"], "The file says needle.",
            "{}",
            mode.name
        );
        assert_eq!(body["choices"][0]["finish_reason"], "stop");
        assert!(body["choices"][0]["message"].get("tool_calls").is_none());

        let requests = task.await.unwrap();
        assert!(
            requests[1].to_string().contains("needle contents"),
            "{}: second request lacks the tool result: {}",
            mode.name,
            requests[1]
        );
        let rows = stored(state.path());
        let roles: Vec<&str> = rows.iter().map(|(role, _)| role.as_str()).collect();
        assert_eq!(
            roles,
            ["user", "assistant_tool_calls", "tool", "assistant"],
            "{}",
            mode.name
        );
        assert_eq!(rows[1].1["calls"][0]["id"], "call_1");
        assert_eq!(rows[2].1["tool_call_id"], "call_1");
        assert!(
            rows[2].1["content"]
                .as_str()
                .unwrap()
                .contains("needle contents")
        );
        assert_eq!(rows[3].1["content"], "The file says needle.");
    }
}

#[tokio::test]
async fn streamed_turn_reports_tool_progress_then_the_final_text() {
    let workspace = tempdir().unwrap();
    std::fs::write(workspace.path().join("note.txt"), "needle contents\n").unwrap();
    let (address, task) = provider(vec![
        Reply {
            content_type: "text/event-stream",
            body: sse(&[
                json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1",
                    "type":"function","function":{"name":"read_file",
                    "arguments":"{\"path\":\"dir/note.txt\"}"}}]},"finish_reason":null}]}),
                json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}),
            ]),
        },
        Reply {
            content_type: "text/event-stream",
            body: sse(&[
                json!({"choices":[{"index":0,"delta":{"content":"Done"},"finish_reason":null}]}),
                json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}),
            ]),
        },
    ])
    .await;
    std::fs::create_dir(workspace.path().join("dir")).unwrap();
    std::fs::write(workspace.path().join("dir/note.txt"), "needle contents\n").unwrap();
    let state = tempdir().unwrap();
    let (_child, base) = start_gateway(
        state.path(),
        workspace.path(),
        "",
        MODES[0].name,
        MODES[0].credential,
        address,
    );
    let response = client()
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(KEY)
        .json(&json!({"stream":true,"messages":[{"role":"user","content":"Read the note"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let text = response.text().await.unwrap();
    let progress: Vec<Value> = text
        .split("\n\n")
        .filter_map(|frame| frame.strip_prefix("event: hermes.tool.progress\ndata: "))
        .map(|data| serde_json::from_str(data).unwrap())
        .collect();
    assert_eq!(
        progress,
        [
            json!({"tool":"read_file","emoji":"\u{1f4d6}","label":"note.txt",
                   "toolCallId":"call_1","status":"running"}),
            json!({"tool":"read_file","toolCallId":"call_1","status":"completed"}),
        ],
        "{text}"
    );
    let running = text.find("\"status\":\"running\"").unwrap();
    let content = text.find("\"content\":\"Done\"").unwrap();
    assert!(running < content, "{text}");
    assert!(text.contains("\"finish_reason\":\"stop\""));
    assert!(text.ends_with("data: [DONE]\n\n"));
    let requests = task.await.unwrap();
    assert!(requests[1].to_string().contains("needle contents"));
}

#[tokio::test]
async fn workspace_writes_follow_the_approval_settings_without_a_prompt() {
    for (config_tail, written) in [
        ("", false),
        ("approvals:\n  mode: off\n", true),
        ("approvals:\n  single_query_mode: approve\n", true),
    ] {
        let workspace = tempdir().unwrap();
        let mode = &MODES[0];
        let (address, task) = provider(vec![
            tool_call(
                mode.name,
                "write_file",
                &json!({"path": "out.txt", "content": "written"}),
            ),
            final_text(mode.name, "Finished."),
        ])
        .await;
        let state = tempdir().unwrap();
        let (_child, base) = start_gateway(
            state.path(),
            workspace.path(),
            config_tail,
            mode.name,
            mode.credential,
            address,
        );
        let response = client()
            .post(format!("{base}/v1/chat/completions"))
            .bearer_auth(KEY)
            .json(&json!({"messages":[{"role":"user","content":"Write it"}]}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::OK, "{config_tail}");
        let body: Value = response.json().await.unwrap();
        assert_eq!(body["choices"][0]["message"]["content"], "Finished.");
        assert_eq!(
            workspace.path().join("out.txt").exists(),
            written,
            "{config_tail}"
        );
        let requests = task.await.unwrap();
        let result = requests[1].to_string();
        if written {
            assert!(result.contains("bytes_written"), "{result}");
        } else {
            assert!(
                result.contains("no approval channel is available"),
                "{result}"
            );
        }
    }
}

#[tokio::test]
async fn the_profile_budget_and_toolset_selection_apply() {
    // A budget of one model call cannot reach the follow-up reply after a tool round.
    let workspace = tempdir().unwrap();
    let mode = &MODES[0];
    let (address, task) = provider(vec![tool_call(mode.name, "todo_list", &json!({}))]).await;
    let state = tempdir().unwrap();
    let (_child, base) = start_gateway(
        state.path(),
        workspace.path(),
        "agent:\n  max_turns: 1\n",
        mode.name,
        mode.credential,
        address,
    );
    let response = client()
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(KEY)
        .json(&json!({"messages":[{"role":"user","content":"Plan"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::BAD_GATEWAY);
    assert_eq!(task.await.unwrap().len(), 1);
    let roles: Vec<String> = stored(state.path())
        .into_iter()
        .map(|(role, _)| role)
        .collect();
    assert_eq!(roles, ["user", "assistant_tool_calls", "tool"]);

    // An explicit empty platform list sends no tools.
    let (address, task) = provider(vec![final_text(mode.name, "Plain")]).await;
    let state = tempdir().unwrap();
    let (_child, base) = start_gateway(
        state.path(),
        workspace.path(),
        "platform_toolsets:\n  api_server: []\n",
        mode.name,
        mode.credential,
        address,
    );
    let response = client()
        .post(format!("{base}/v1/chat/completions"))
        .bearer_auth(KEY)
        .json(&json!({"messages":[{"role":"user","content":"Hi"}]}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert!(task.await.unwrap()[0].get("tools").is_none());
}
