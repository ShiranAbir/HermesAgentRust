#![forbid(unsafe_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

fn read_request(socket: &std::net::TcpStream) {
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
    let mut request = vec![0; length];
    reader.read_exact(&mut request).unwrap();
}

/// Run one `hermes chat` turn against a loopback server that returns `body`.
fn chat(state: &std::path::Path, extra: &[&str], mode: &str, key: &str, body: Value) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let body = body.to_string();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        read_request(&socket);
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let output = Command::new(env!("CARGO_BIN_EXE_hermes"))
        .env(key, "usage-key")
        .arg("--state-dir")
        .arg(state)
        .args([
            "chat",
            "-q",
            "Hi",
            "--model",
            "local-model",
            "--base-url",
            &base,
            "--api-mode",
            mode,
            "--json",
        ])
        .args(extra)
        .output()
        .unwrap();
    server.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

type Row = (i64, i64, i64, i64, i64, i64, String, Option<String>);

fn rows(state: &std::path::Path) -> Vec<Row> {
    let database = rusqlite::Connection::open(state.join("sessions.sqlite3")).unwrap();
    let mut statement = database
        .prepare(
            "SELECT input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, \
             reasoning_tokens, api_call_count, cost_status, model FROM session_metadata",
        )
        .unwrap();
    statement
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn completed_chat_completions_call_persists_counters_with_unknown_cost() {
    let home = tempfile::tempdir().unwrap();
    chat(
        home.path(),
        &[],
        "chat_completions",
        "HERMES_CHAT_COMPLETIONS_API_KEY",
        json!({
            "choices": [{"index": 0, "message": {"role": "assistant", "content": "Hello"},
                         "finish_reason": "stop"}],
            "usage": {
                "prompt_tokens": 100, "completion_tokens": 9,
                "prompt_tokens_details": {"cached_tokens": 20},
                "completion_tokens_details": {"reasoning_tokens": 4}
            }
        }),
    );
    assert_eq!(
        rows(home.path()),
        vec![(
            80,
            9,
            20,
            0,
            4,
            1,
            "unknown".into(),
            Some("local-model".into())
        )]
    );
}

#[test]
fn anthropic_call_persists_cache_counters() {
    let home = tempfile::tempdir().unwrap();
    chat(
        home.path(),
        &[],
        "anthropic_messages",
        "HERMES_ANTHROPIC_MESSAGES_API_KEY",
        json!({
            "role": "assistant",
            "content": [{"type": "text", "text": "Hello"}],
            "stop_reason": "end_turn",
            "usage": {
                "input_tokens": 10, "output_tokens": 5, "cache_read_input_tokens": 2,
                "cache_creation_input_tokens": 8,
                "cache_creation": {"ephemeral_5m_input_tokens": 3, "ephemeral_1h_input_tokens": 5}
            }
        }),
    );
    assert_eq!(
        rows(home.path()),
        vec![(
            10,
            5,
            2,
            8,
            0,
            1,
            "unknown".into(),
            Some("local-model".into())
        )]
    );
}
