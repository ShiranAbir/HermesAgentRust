#![forbid(unsafe_code)]

//! Thinking-only reply recovery (`agent/turn_empty_response.py`) for the chat-completions and
//! Anthropic adapters, against loopback servers that script one reply per request.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

const NUDGE: &str = "[System: Your previous response contained only internal reasoning and never produced a visible answer or tool call. Do not keep thinking. Produce your final answer as plain text now (or make the tool call you were planning).]";

#[derive(Clone, Copy, PartialEq)]
enum Wire {
    Chat,
    Anthropic,
}

/// A scripted reply: reasoning only (`None`) or a visible answer.
type Scripted = Option<&'static str>;

fn buffered(wire: Wire, reply: Scripted) -> Value {
    match (wire, reply) {
        (Wire::Chat, None) => json!({"choices": [{"finish_reason": "stop", "message": {
            "role": "assistant", "content": null, "reasoning_content": "pondering"}}]}),
        (Wire::Chat, Some(text)) => json!({"choices": [{"finish_reason": "stop", "message": {
            "role": "assistant", "content": text}}]}),
        (Wire::Anthropic, None) => json!({"role": "assistant", "stop_reason": "end_turn",
            "content": [{"type": "thinking", "thinking": "pondering", "signature": "sig"}]}),
        (Wire::Anthropic, Some(text)) => json!({"role": "assistant", "stop_reason": "end_turn",
            "content": [{"type": "text", "text": text}]}),
    }
}

fn frames(wire: Wire, reply: Scripted) -> Vec<Value> {
    match (wire, reply) {
        (Wire::Chat, reply) => {
            let mut out = vec![match reply {
                None => {
                    json!({"choices": [{"index": 0, "delta": {"reasoning_content": "pondering"}}]})
                }
                Some(text) => json!({"choices": [{"index": 0, "delta": {"content": text}}]}),
            }];
            out.push(json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}));
            out
        }
        (Wire::Anthropic, reply) => {
            let mut out = vec![json!({"type": "message_start", "message": {"role": "assistant"}})];
            match reply {
                None => {
                    out.push(
                        json!({"type": "content_block_start", "index": 0, "content_block": {
                        "type": "thinking", "thinking": "", "signature": "sig"}}),
                    );
                    out.push(json!({"type": "content_block_delta", "index": 0,
                        "delta": {"type": "thinking_delta", "thinking": "pondering"}}));
                }
                Some(text) => {
                    out.push(json!({"type": "content_block_start", "index": 0,
                        "content_block": {"type": "text", "text": ""}}));
                    out.push(json!({"type": "content_block_delta", "index": 0,
                        "delta": {"type": "text_delta", "text": text}}));
                }
            }
            out.push(json!({"type": "content_block_stop", "index": 0}));
            out.push(json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}));
            out.push(json!({"type": "message_stop"}));
            out
        }
    }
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
    let mut request = vec![0; length];
    reader.read_exact(&mut request).unwrap();
    serde_json::from_slice(&request).unwrap()
}

fn serve(
    wire: Wire,
    replies: Vec<Scripted>,
    stream: bool,
) -> (String, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let mut requests = Vec::new();
        for reply in replies {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            requests.push(read_request(&socket));
            if stream {
                write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n").unwrap();
                for frame in frames(wire, reply) {
                    write!(socket, "data: {frame}\n\n").unwrap();
                }
                if wire == Wire::Chat {
                    write!(socket, "data: [DONE]\n\n").unwrap();
                }
            } else {
                let body = buffered(wire, reply).to_string();
                write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        }
        requests
    });
    (base, server)
}

fn chat(wire: Wire, base: &str, stream: bool) -> Value {
    try_chat(wire, base, stream).unwrap()
}

fn try_chat(wire: Wire, base: &str, stream: bool) -> Result<Value, String> {
    let home = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_hermes"));
    command
        .env_remove("ANTHROPIC_API_KEY")
        .arg("--state-dir")
        .arg(home.path())
        .args(["chat", "-q", "Hi", "--model", "test", "--base-url", base])
        .args(["--fixture-tools", "--json"]);
    if wire == Wire::Anthropic {
        command.args(["--api-mode", "anthropic_messages"]);
    }
    if stream {
        command.arg("--stream");
    }
    let output = command.output().unwrap();
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let stdout = String::from_utf8(output.stdout).unwrap();
    Ok(serde_json::from_str(stdout.lines().last().unwrap()).unwrap())
}

/// The last user message's text, nudge suffix included.
fn last_user(request: &Value) -> String {
    let message = request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rfind(|m| m["role"] == "user")
        .unwrap();
    match &message["content"] {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

#[test]
fn thinking_only_replies_get_two_request_only_completion_nudges() {
    for wire in [Wire::Chat, Wire::Anthropic] {
        for stream in [false, true] {
            let (base, server) = serve(wire, vec![None, None, Some("Now answering.")], stream);
            let reply = chat(wire, &base, stream);
            assert_eq!(reply["response"], "Now answering.");
            let requests = server.join().unwrap();
            assert_eq!(last_user(&requests[0]), "Hi");
            assert_eq!(last_user(&requests[1]), format!("Hi\n\n{NUDGE}"));
            assert_eq!(last_user(&requests[2]), format!("Hi\n\n{NUDGE}"));
            // The reasoning-only attempts are never stored as assistant turns.
            for request in &requests {
                let assistants = request["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|m| m["role"] == "assistant")
                    .count();
                assert_eq!(assistants, 0);
            }
        }
    }
}

#[test]
fn the_ladder_ends_after_two_nudges_with_the_empty_response_error() {
    for wire in [Wire::Chat, Wire::Anthropic] {
        let (base, server) = serve(wire, vec![None, None, None], false);
        let error = try_chat(wire, &base, false).unwrap_err();
        assert!(error.contains("empty response"), "{error}");
        assert_eq!(server.join().unwrap().len(), 3);
    }
}
