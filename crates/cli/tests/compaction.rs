#![forbid(unsafe_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Output};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;

fn run(root: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(root.join("state"))
        .args(arguments)
        .output()
        .expect("launch CLI")
}

fn text(output: &Output) -> &str {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::str::from_utf8(&output.stdout).expect("UTF-8 output")
}

fn fixture(root: &Path, steps: Value) -> String {
    let path = root.join("replies.json");
    std::fs::write(&path, steps.to_string()).expect("write fixture");
    path.to_str().expect("UTF-8 path").to_owned()
}

fn chat(root: &Path, session: Option<&str>, query: &str, steps: Value) -> Value {
    let config = fixture(root, steps);
    let mut arguments = vec!["chat", "-q", query, "--fixture", &config, "--json"];
    if let Some(session) = session {
        arguments.extend(["--resume", session]);
    }
    let output = run(root, &arguments);
    let events: Vec<Value> = text(&output)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    events.last().unwrap().clone()
}

fn reply(text: &str) -> Value {
    json!({"reply": {"type": "text", "chunks": [text]}})
}

fn query(index: usize) -> String {
    format!(
        "question {index}: {}",
        "lorem ipsum dolor sit amet ".repeat(85)
    )
}

#[test]
fn long_session_is_summarized_and_resumes_from_the_compacted_history() {
    let directory = TempDir::new().expect("temporary profile");
    let root = directory.path();
    std::fs::create_dir_all(root.join("state")).unwrap();
    // A 4,000 token window triggers compaction at 3,400 estimated tokens.
    std::fs::write(
        root.join("state/config.yaml"),
        "model: {context_length: 4000}\ncompression: {protect_first_n: 1}\n",
    )
    .unwrap();

    let first = chat(root, None, &query(0), json!([reply("answer 0")]));
    let session = first["session_id"].as_str().unwrap().to_owned();
    for index in 1..5 {
        chat(
            root,
            Some(&session),
            &query(index),
            json!([reply(&format!("answer {index}"))]),
        );
    }
    let before = text(&run(root, &["transcript", &session])).to_owned();

    // The sixth request crosses the trigger: the summary step must come first.
    chat(
        root,
        Some(&session),
        &query(5),
        json!([{"summary": "## Historical Task Snapshot\nStale task\n\n## Goal\nSCRIPTED SUMMARY"}, reply("answer 5")]),
    );
    let after: Vec<Value> =
        serde_json::from_str(text(&run(root, &["transcript", &session]))).unwrap();
    let earlier: Vec<Value> = serde_json::from_str(&before).unwrap();
    assert_eq!(
        &after[..earlier.len()],
        &earlier[..],
        "stored rows are kept"
    );
    assert_eq!(after.len(), earlier.len() + 2);

    // Resume: the model reads the saved compaction, not the full transcript, and does not
    // summarize again.
    let connection = rusqlite::Connection::open(root.join("state/sessions.sqlite3")).unwrap();
    let (covered, payload): (i64, String) = connection
        .query_row(
            "SELECT covered, payload FROM compactions WHERE session_id = ?1",
            [&session],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(covered as usize, earlier.len() + 1);
    let saved: Vec<Value> = serde_json::from_str(&payload).unwrap();
    assert!(saved.len() < earlier.len() + 1);
    assert!(payload.contains("SCRIPTED SUMMARY"));
    let mut expected = saved;
    expected.push(json!({"role": "assistant", "content": "answer 5"}));
    expected.push(json!({"role": "user", "content": "short follow-up"}));
    chat(
        root,
        Some(&session),
        "short follow-up",
        json!([{"expected_messages": expected, "reply": {"type": "text", "chunks": ["ok"]}}]),
    );
}

#[test]
fn compaction_rebuilds_the_stored_system_prompt_from_the_current_persona_and_memory() {
    let directory = TempDir::new().expect("temporary profile");
    let root = directory.path();
    let state = root.join("state");
    std::fs::create_dir_all(state.join("memories")).unwrap();
    std::fs::write(
        state.join("config.yaml"),
        "model: {context_length: 4000}\ncompression: {protect_first_n: 1}\n",
    )
    .unwrap();
    std::fs::write(state.join("SOUL.md"), "PERSONA_ONE\n").unwrap();
    std::fs::write(state.join("memories/MEMORY.md"), "Fact A").unwrap();

    let first = chat(root, None, &query(0), json!([reply("answer 0")]));
    let session = first["session_id"].as_str().unwrap().to_owned();
    let stored = |session: &str| -> String {
        rusqlite::Connection::open(state.join("sessions.sqlite3"))
            .unwrap()
            .query_row(
                "SELECT system_prompt FROM session_metadata WHERE session_id = ?1",
                [session],
                |row| row.get(0),
            )
            .unwrap()
    };
    let original = stored(&session);
    assert!(original.starts_with("PERSONA_ONE") && original.contains("Fact A"));
    for index in 1..5 {
        chat(
            root,
            Some(&session),
            &query(index),
            json!([reply(&format!("answer {index}"))]),
        );
    }
    // Edits never reach an uncompacted session.
    std::fs::write(state.join("SOUL.md"), "PERSONA_TWO\n").unwrap();
    std::fs::write(state.join("memories/MEMORY.md"), "Fact B").unwrap();
    assert_eq!(stored(&session), original);

    chat(
        root,
        Some(&session),
        &query(5),
        json!([{"summary": "## Goal\nSCRIPTED SUMMARY"}, reply("answer 5")]),
    );
    let rebuilt = stored(&session);
    assert!(rebuilt.starts_with("PERSONA_TWO"), "{rebuilt}");
    assert!(rebuilt.contains("Fact B") && !rebuilt.contains("Fact A"));
}

#[test]
fn disabled_compression_sends_the_full_history() {
    let directory = TempDir::new().expect("temporary profile");
    let root = directory.path();
    std::fs::create_dir_all(root.join("state")).unwrap();
    std::fs::write(
        root.join("state/config.yaml"),
        "model: {context_length: 4000}\ncompression: {enabled: false, protect_first_n: 1}\n",
    )
    .unwrap();
    let first = chat(root, None, &query(0), json!([reply("answer 0")]));
    let session = first["session_id"].as_str().unwrap().to_owned();
    for index in 1..6 {
        chat(
            root,
            Some(&session),
            &query(index),
            json!([reply(&format!("answer {index}"))]),
        );
    }
    let rows: Vec<Value> =
        serde_json::from_str(text(&run(root, &["transcript", &session]))).unwrap();
    assert_eq!(rows.len(), 12);
}

fn read_request(socket: &std::net::TcpStream) -> Value {
    let mut reader = BufReader::new(socket);
    let headers: Vec<_> = (&mut reader)
        .lines()
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty())
        .collect();
    let length = headers
        .iter()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().unwrap())
        })
        .unwrap();
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    serde_json::from_slice(&body).unwrap()
}

/// Seed a session past the compaction trigger with the fixture model, then resume it against
/// a loopback endpoint in `mode`. The first request must be the tool-less summary call.
fn native_summary(mode: &str, key_name: &str, summary: Value, reply: Value) -> Vec<Value> {
    let directory = TempDir::new().expect("temporary profile");
    let root = directory.path();
    std::fs::create_dir_all(root.join("state")).unwrap();
    std::fs::write(
        root.join("state/config.yaml"),
        "model: {context_length: 4000}\ncompression: {protect_first_n: 1}\n",
    )
    .unwrap();
    let first = chat(root, None, &query(0), json!([self::reply("answer 0")]));
    let session = first["session_id"].as_str().unwrap().to_owned();
    for index in 1..5 {
        chat(
            root,
            Some(&session),
            &query(index),
            json!([self::reply("answer")]),
        );
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let mut requests = Vec::new();
        for body in [summary, reply] {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            requests.push(read_request(&socket));
            let body = body.to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        requests
    });
    let mut command = Command::new(env!("CARGO_BIN_EXE_hermes"));
    // A cleared environment must still carry what Windows needs to start the process.
    command.env_clear().env(key_name, "loopback-key");
    for name in ["SystemRoot", "WINDIR", "PATH"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let output = command
        .arg("--state-dir")
        .arg(root.join("state"))
        .args([
            "chat",
            "-q",
            &query(5),
            "--resume",
            &session,
            "--model",
            "test",
            "--base-url",
            &base,
            "--api-mode",
            mode,
            "--json",
        ])
        .output()
        .unwrap();
    let requests = server.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    requests
}

#[test]
fn anthropic_messages_summary_request_has_system_no_tools_and_the_output_limit() {
    let requests = native_summary(
        "anthropic_messages",
        "HERMES_ANTHROPIC_MESSAGES_API_KEY",
        json!({"role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":"## Historical Task Snapshot\nStale task\n\n## Goal\nNATIVE ANTHROPIC SUMMARY"}]}),
        json!({"role":"assistant","stop_reason":"end_turn","content":[{"type":"text","text":"done"}]}),
    );
    let summary = &requests[0];
    assert!(
        summary["system"]
            .as_str()
            .unwrap()
            .contains("summarization agent")
    );
    assert_eq!(summary["max_tokens"], 128000);
    assert!(summary.get("tools").is_none() && summary.get("stream").is_none());
    assert_eq!(summary["messages"][0]["role"], "user");
    let last = summary["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(last["role"], "user");
    assert!(
        last["content"]
            .as_str()
            .unwrap()
            .starts_with("TURNS TO SUMMARIZE:")
    );
    let next = requests[1]["messages"].to_string();
    assert!(next.contains("NATIVE ANTHROPIC SUMMARY"), "{next}");
}

#[test]
fn responses_summary_request_has_instructions_store_false_and_no_tools() {
    let requests = native_summary(
        "codex_responses",
        "HERMES_RESPONSES_API_KEY",
        json!({"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"## Historical Task Snapshot\nStale task\n\n## Goal\nNATIVE RESPONSES SUMMARY"}]}]}),
        json!({"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"done"}]}]}),
    );
    let summary = &requests[0];
    assert!(
        summary["instructions"]
            .as_str()
            .unwrap()
            .contains("summarization agent")
    );
    assert_eq!(summary["store"], false);
    for field in [
        "tools",
        "include",
        "reasoning",
        "stream",
        "max_output_tokens",
    ] {
        assert!(summary.get(field).is_none(), "{field}");
    }
    assert_eq!(summary["input"][0]["role"], "user");
    let last = summary["input"].as_array().unwrap().last().unwrap();
    assert!(
        last["content"]
            .as_str()
            .unwrap()
            .starts_with("TURNS TO SUMMARIZE:")
    );
    let next = requests[1]["input"].to_string();
    assert!(next.contains("NATIVE RESPONSES SUMMARY"), "{next}");
}

/// Seed a session past the trigger with the fixture model, then resume it against a loopback
/// Chat Completions endpoint that answers `responses` (status, body) in order. The profile
/// config points at the endpoint, so `extra_config` (for example `auxiliary.compression`)
/// applies. Returns the request bodies, the state directory's session id and its root.
fn scripted_endpoint(
    extra_config: &str,
    responses: Vec<(u16, Value)>,
) -> (Vec<Value>, String, TempDir) {
    let directory = TempDir::new().expect("temporary profile");
    let root = directory.path();
    std::fs::create_dir_all(root.join("state")).unwrap();
    std::fs::write(
        root.join("state/config.yaml"),
        "model: {context_length: 4000}\ncompression: {protect_first_n: 1}\n",
    )
    .unwrap();
    let first = chat(root, None, &query(0), json!([self::reply("answer 0")]));
    let session = first["session_id"].as_str().unwrap().to_owned();
    for index in 1..5 {
        chat(
            root,
            Some(&session),
            &query(index),
            json!([self::reply("answer")]),
        );
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    std::fs::write(
        root.join("state/config.yaml"),
        format!(
            "model: {{default: main-model, base_url: '{base}', context_length: 4000}}\ncompression: {{protect_first_n: 1}}\n{extra_config}"
        ),
    )
    .unwrap();
    let count = responses.len();
    let server = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, body) in responses {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            requests.push(read_request(&socket));
            let body = body.to_string();
            write!(
                socket,
                "HTTP/1.1 {status} Status\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        requests
    });
    let mut command = Command::new(env!("CARGO_BIN_EXE_hermes"));
    command
        .env_clear()
        .env("HERMES_CHAT_COMPLETIONS_API_KEY", "loopback-key");
    for name in ["SystemRoot", "WINDIR", "PATH"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let output = command
        .arg("--state-dir")
        .arg(root.join("state"))
        .args(["chat", "-q", &query(5), "--resume", &session, "--json"])
        .output()
        .unwrap();
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), count);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (requests, session, directory)
}

fn completion(content: &str, finish: &str) -> Value {
    json!({
        "choices": [{"message": {"role": "assistant", "content": content}, "finish_reason": finish}],
        "usage": {"prompt_tokens": 1200, "completion_tokens": 30}
    })
}

#[test]
fn a_failed_summary_model_is_retried_once_on_the_main_model() {
    let summary = "## Historical Task Snapshot\nStale task\n\n## Goal\nMAIN MODEL SUMMARY";
    let (requests, _, _directory) = scripted_endpoint(
        "auxiliary: {compression: {provider: auto, model: cheap-summarizer}}\n",
        vec![
            (500, json!({"error": "aux down"})),
            (200, completion(summary, "stop")),
            (200, completion("done", "stop")),
        ],
    );
    assert_eq!(requests[0]["model"], "cheap-summarizer");
    assert_eq!(requests[1]["model"], "main-model");
    assert_eq!(requests[0]["messages"], requests[1]["messages"]);
    assert_eq!(requests[2]["model"], "main-model");
    assert!(
        requests[2]["messages"]
            .to_string()
            .contains("MAIN MODEL SUMMARY")
    );
}

#[test]
fn a_status_error_without_a_summary_model_is_not_retried_and_access_errors_keep_the_history() {
    let (requests, session, directory) = scripted_endpoint(
        "",
        vec![
            (401, json!({"error": "bad key"})),
            (200, completion("done", "stop")),
        ],
    );
    assert_eq!(requests[0]["model"], "main-model");
    assert!(
        !requests[1]["messages"]
            .to_string()
            .contains("REFERENCE ONLY")
    );
    let connection =
        rusqlite::Connection::open(directory.path().join("state/sessions.sqlite3")).unwrap();
    let compactions: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM compactions WHERE session_id = ?1",
            [&session],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(compactions, 0);
    let payload: String = connection
        .query_row(
            "SELECT payload FROM compaction_guards WHERE session_id = ?1",
            [&session],
            |row| row.get(0),
        )
        .unwrap();
    assert!(payload.contains("HTTP status 401"), "{payload}");
}

#[test]
fn a_truncated_summary_response_still_records_its_usage_and_keeps_the_history() {
    let (requests, session, directory) = scripted_endpoint(
        "",
        vec![
            (200, completion("partial", "length")),
            (200, completion("done", "stop")),
        ],
    );
    assert!(
        !requests[1]["messages"]
            .to_string()
            .contains("REFERENCE ONLY")
    );
    let connection =
        rusqlite::Connection::open(directory.path().join("state/sessions.sqlite3")).unwrap();
    let (calls, input): (i64, i64) = connection
        .query_row(
            "SELECT api_call_count, input_tokens FROM session_model_usage \
             WHERE session_id = ?1 AND task = 'compression'",
            [&session],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((calls, input), (1, 1200));
}
