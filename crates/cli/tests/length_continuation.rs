#![forbid(unsafe_code)]

//! Output-cap truncation recovery for the chat-completions and Anthropic adapters, against
//! loopback servers that script one reply per request.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

const OUTPUT_LIMIT_NUDGE: &str = "[System: Your previous response was truncated by the output length limit. Continue exactly where you left off. Do not restart or repeat prior text. Finish the answer directly.]";

#[derive(Clone, Copy, PartialEq)]
enum Wire {
    Chat,
    Anthropic,
}

/// One scripted reply: the model's visible text, a tool call cut at its input, and the
/// provider's stop signal (`finish_reason` / `stop_reason`).
#[derive(Clone)]
struct Scripted {
    stop: &'static str,
    text: &'static str,
    call: bool,
    details: Option<Value>,
}

fn say(stop: &'static str, text: &'static str) -> Scripted {
    Scripted {
        stop,
        text,
        call: false,
        details: None,
    }
}

fn cut_call(stop: &'static str, text: &'static str) -> Scripted {
    Scripted {
        call: true,
        ..say(stop, text)
    }
}

fn buffered(wire: Wire, reply: &Scripted) -> Value {
    match wire {
        Wire::Chat => {
            let mut message = json!({"role": "assistant", "content": reply.text});
            if reply.call {
                message["tool_calls"] = json!([{
                    "id": "call_1", "type": "function",
                    "function": {"name": "fixture_echo", "arguments": "{\"text\":\"hi\"}"}
                }]);
            }
            json!({"choices": [{"finish_reason": reply.stop, "message": message}]})
        }
        Wire::Anthropic => {
            let mut content = Vec::new();
            if !reply.text.is_empty() {
                content.push(json!({"type": "text", "text": reply.text}));
            }
            if reply.call {
                content.push(json!({
                    "type": "tool_use", "id": "toolu_1", "name": "fixture_echo", "input": {}
                }));
            }
            let mut body =
                json!({"role": "assistant", "stop_reason": reply.stop, "content": content});
            if let Some(details) = &reply.details {
                body["stop_details"] = details.clone();
            }
            body
        }
    }
}

fn frames(wire: Wire, reply: &Scripted) -> Vec<Value> {
    match wire {
        Wire::Chat => {
            let mut out = Vec::new();
            if !reply.text.is_empty() {
                out.push(json!({"choices": [{"index": 0, "delta": {"content": reply.text}}]}));
            }
            if reply.call {
                out.push(json!({"choices": [{"index": 0, "delta": {"tool_calls": [{
                    "index": 0, "id": "call_1", "type": "function",
                    "function": {"name": "fixture_echo", "arguments": "{\"text\":"}
                }]}}]}));
            }
            out.push(json!({"choices": [{"index": 0, "delta": {}, "finish_reason": reply.stop}]}));
            out
        }
        Wire::Anthropic => {
            let mut out = vec![json!({"type": "message_start", "message": {"role": "assistant"}})];
            let mut index = 0;
            if !reply.text.is_empty() {
                out.push(json!({"type": "content_block_start", "index": index,
                    "content_block": {"type": "text", "text": ""}}));
                out.push(json!({"type": "content_block_delta", "index": index,
                    "delta": {"type": "text_delta", "text": reply.text}}));
                out.push(json!({"type": "content_block_stop", "index": index}));
                index += 1;
            }
            if reply.call {
                out.push(
                    json!({"type": "content_block_start", "index": index, "content_block": {
                        "type": "tool_use", "id": "toolu_1", "name": "fixture_echo", "input": {}
                    }}),
                );
                out.push(json!({"type": "content_block_delta", "index": index,
                    "delta": {"type": "input_json_delta", "partial_json": "{\"text\":"}}));
                out.push(json!({"type": "content_block_stop", "index": index}));
            }
            let mut delta = json!({"stop_reason": reply.stop});
            if let Some(details) = &reply.details {
                delta["stop_details"] = details.clone();
            }
            out.push(json!({"type": "message_delta", "delta": delta}));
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
                for frame in frames(wire, &reply) {
                    write!(socket, "data: {frame}\n\n").unwrap();
                }
                if wire == Wire::Chat {
                    write!(socket, "data: [DONE]\n\n").unwrap();
                }
            } else {
                let body = buffered(wire, &reply).to_string();
                write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        }
        requests
    });
    (base, server)
}

/// Run one `chat -q Hi` turn; the last stdout JSON line, or the failure's stderr.
fn chat(wire: Wire, base: &str, stream: bool) -> Result<Value, String> {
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

fn run(wire: Wire, replies: Vec<Scripted>, stream: bool) -> (Value, Vec<Value>) {
    let (base, server) = serve(wire, replies, stream);
    let reply = chat(wire, &base, stream).unwrap();
    (reply, server.join().unwrap())
}

/// The turns after the user's `Hi`, as `(role, text)`.
fn tail(wire: Wire, request: &Value) -> Vec<(String, String)> {
    let messages = request["messages"].as_array().unwrap();
    let mut out = Vec::new();
    for message in messages {
        let role = message["role"].as_str().unwrap().to_owned();
        let text = match &message["content"] {
            Value::String(text) => text.clone(),
            Value::Array(blocks) => blocks
                .iter()
                .filter_map(|block| block["text"].as_str())
                .collect::<Vec<_>>()
                .join(""),
            _ => String::new(),
        };
        if role != "system" {
            out.push((role, text));
        }
    }
    let _ = wire;
    out
}

fn pair(role: &str, text: &str) -> (String, String) {
    (role.to_owned(), text.to_owned())
}

const WIRES: [Wire; 2] = [Wire::Chat, Wire::Anthropic];
const LENGTH: fn(Wire) -> &'static str = |wire| match wire {
    Wire::Chat => "length",
    Wire::Anthropic => "max_tokens",
};

#[test]
fn text_truncation_is_continued_with_the_output_limit_nudge() {
    for wire in WIRES {
        for stream in [false, true] {
            let cut = LENGTH(wire);
            let (reply, requests) = run(
                wire,
                vec![
                    say(cut, "Hello "),
                    say(cut, "wor"),
                    say(
                        if wire == Wire::Chat {
                            "stop"
                        } else {
                            "end_turn"
                        },
                        "ld.",
                    ),
                ],
                stream,
            );
            assert_eq!(reply["response"], "Hello wor\nld.");
            assert_eq!(requests.len(), 3);
            assert_eq!(tail(wire, &requests[0]), [pair("user", "Hi")]);
            let first = [
                pair("user", "Hi"),
                pair("assistant", "Hello "),
                pair("user", OUTPUT_LIMIT_NUDGE),
            ];
            assert_eq!(tail(wire, &requests[1]), first);
            let mut second = first.to_vec();
            second.extend([pair("assistant", "wor"), pair("user", OUTPUT_LIMIT_NUDGE)]);
            // Anthropic merges the same-role rows the nudge sequence produces.
            if wire == Wire::Chat {
                assert_eq!(tail(wire, &requests[2]), second);
            } else {
                let merged = tail(wire, &requests[2]);
                assert_eq!(merged[0].0, "user");
                assert!(merged[0].1.starts_with("Hi"));
                assert!(merged.iter().any(|(_, text)| text == "wor"));
            }
        }
    }
}

#[test]
fn reasoning_only_truncation_continues_with_just_the_nudge() {
    for wire in WIRES {
        let cut = LENGTH(wire);
        let (reply, requests) = run(
            wire,
            vec![
                say(cut, ""),
                say(
                    if wire == Wire::Chat {
                        "stop"
                    } else {
                        "end_turn"
                    },
                    "Done.",
                ),
            ],
            false,
        );
        assert_eq!(reply["response"], "Done.");
        let sent = tail(wire, &requests[1]);
        assert!(!sent.iter().any(|(role, _)| role == "assistant"));
        assert!(
            sent.iter()
                .any(|(_, text)| text.contains(OUTPUT_LIMIT_NUDGE))
        );
    }
}

#[test]
fn the_fourth_truncation_keeps_the_stitched_partial() {
    for wire in WIRES {
        for stream in [false, true] {
            let cut = say(LENGTH(wire), "more ");
            let (reply, requests) = run(wire, vec![cut; 4], stream);
            assert_eq!(requests.len(), 4);
            let text = reply["response"].as_str().unwrap();
            if stream {
                assert_eq!(text, "more more more more ");
            } else {
                assert_eq!(text, "more more more more");
            }
        }
    }
}

#[test]
fn a_ceiling_with_no_visible_text_explains_itself() {
    for wire in WIRES {
        let (reply, requests) = run(wire, vec![say(LENGTH(wire), ""); 4], false);
        assert_eq!(requests.len(), 4);
        assert!(
            reply["response"]
                .as_str()
                .unwrap()
                .contains("No visible answer was produced")
        );
    }
}

#[test]
fn thinking_that_ate_the_budget_is_not_continued() {
    for wire in WIRES {
        let (reply, requests) = run(wire, vec![say(LENGTH(wire), "<think>pondering")], false);
        assert_eq!(requests.len(), 1);
        assert!(
            reply["response"]
                .as_str()
                .unwrap()
                .contains("Thinking Budget Exhausted")
        );
    }
}

#[test]
fn truncated_tool_calls_retry_with_a_boosted_cap_then_refuse() {
    for wire in WIRES {
        for stream in [false, true] {
            let ok = say(
                if wire == Wire::Chat {
                    "stop"
                } else {
                    "end_turn"
                },
                "Fine.",
            );
            let (reply, requests) = run(
                wire,
                vec![cut_call(LENGTH(wire), ""), cut_call(LENGTH(wire), ""), ok],
                stream,
            );
            assert_eq!(reply["response"], "Fine.");
            assert_eq!(requests.len(), 3);
            // The broken call is never replayed: every retry carries the same history.
            for request in &requests {
                assert_eq!(request["messages"], requests[0]["messages"]);
            }
            if wire == Wire::Chat {
                assert!(requests[0].get("max_tokens").is_none());
                assert_eq!(requests[1]["max_tokens"], 8192);
                assert_eq!(requests[2]["max_tokens"], 16384);
            } else {
                // Anthropic already sends the model's output limit: nothing to boost.
                assert_eq!(requests[1]["max_tokens"], requests[0]["max_tokens"]);
            }

            let (reply, requests) = run(wire, vec![cut_call(LENGTH(wire), ""); 5], stream);
            assert_eq!(requests.len(), 5);
            let text = reply["response"].as_str().unwrap();
            assert!(
                text.contains("Hermes didn't run the incomplete action"),
                "{text}"
            );
        }
    }
}

#[test]
fn refusals_become_a_policy_reply() {
    for stream in [false, true] {
        let (reply, requests) = run(
            Wire::Chat,
            vec![say("content_filter", "Cannot help")],
            stream,
        );
        assert_eq!(requests.len(), 1);
        let text = reply["response"].as_str().unwrap();
        assert!(
            text.contains("safety filter refused this request"),
            "{text}"
        );
        assert!(text.ends_with("Provider said: Cannot help"), "{text}");

        let refusal = Scripted {
            details: Some(json!({"category": "cyber"})),
            ..say("refusal", "")
        };
        let (reply, requests) = run(Wire::Anthropic, vec![refusal], stream);
        assert_eq!(requests.len(), 1);
        let text = reply["response"].as_str().unwrap();
        assert!(
            text.ends_with("Provider said: provider refusal category: cyber"),
            "{text}"
        );
    }
}

#[test]
fn anthropic_context_window_stop_counts_as_truncation() {
    let (reply, requests) = run(
        Wire::Anthropic,
        vec![
            say("model_context_window_exceeded", "Part one."),
            say("end_turn", "Part two."),
        ],
        false,
    );
    assert_eq!(requests.len(), 2);
    assert_eq!(reply["response"], "Part one.\nPart two.");
}

fn looped(chars: usize) -> &'static str {
    let line = "I keep saying the very same sentence over and over again.\n";
    Box::leak(line.repeat(chars / line.len() + 1).into_boxed_str())
}

#[test]
fn repetition_dominated_truncation_aborts_before_any_continuation() {
    for wire in WIRES {
        for stream in [false, true] {
            let (reply, requests) = run(wire, vec![say(LENGTH(wire), looped(1200))], stream);
            assert_eq!(requests.len(), 1, "no continuation nudge");
            let text = reply["response"].as_str().unwrap();
            assert!(text.contains("Repetition Detected"), "{text}");
            assert!(text.contains("continuing would only produce more repeated text"));
        }
    }
}

#[test]
fn short_repetitive_truncation_is_still_continued() {
    for wire in WIRES {
        let stop = if wire == Wire::Chat {
            "stop"
        } else {
            "end_turn"
        };
        let (reply, requests) = run(
            wire,
            vec![
                say(LENGTH(wire), "ha ha ha ha ha ha ha ha"),
                say(stop, "done"),
            ],
            false,
        );
        assert_eq!(requests.len(), 2);
        assert!(reply["response"].as_str().unwrap().ends_with("done"));
    }
}

#[test]
fn runaway_completed_reply_is_discarded_at_stop_scale() {
    for wire in WIRES {
        let stop = if wire == Wire::Chat {
            "stop"
        } else {
            "end_turn"
        };
        let (reply, _) = run(wire, vec![say(stop, looped(20_000))], false);
        let text = reply["response"].as_str().unwrap();
        assert!(
            text.contains("so the repeated output was discarded"),
            "{text}"
        );
        // Below runaway scale an asked-for repeat is delivered.
        let (reply, _) = run(wire, vec![say(stop, looped(4_000))], false);
        assert!(reply["response"].as_str().unwrap().len() >= 4_000);
    }
}

#[test]
fn live_chat_stream_loop_is_cut() {
    let (reply, requests) = run(Wire::Chat, vec![say("stop", looped(20_000))], true);
    assert_eq!(requests.len(), 1);
    let text = reply["response"].as_str().unwrap();
    assert!(
        text.contains("the stream was stopped instead of running on"),
        "{text}"
    );
}

#[test]
fn live_anthropic_stream_loop_is_cut() {
    let (reply, requests) = run(Wire::Anthropic, vec![say("end_turn", looped(20_000))], true);
    assert_eq!(requests.len(), 1);
    let text = reply["response"].as_str().unwrap();
    assert!(
        text.contains("the stream was stopped instead of running on"),
        "{text}"
    );
}

/// Serve one raw reply body and run one `chat -q Hi` turn on `api_mode`.
fn run_raw(api_mode: &str, stream: bool, content_type: &str, body: String) -> Value {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let content_type = content_type.to_owned();
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        read_request(&socket);
        // The client may drop the connection once it cuts the stream.
        let _ = write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
    });
    let home = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_hermes"));
    command
        .env_remove("ANTHROPIC_API_KEY")
        .arg("--state-dir")
        .arg(home.path())
        .args(["chat", "-q", "Hi", "--model", "test", "--base-url", &base])
        .args(["--fixture-tools", "--json", "--api-mode", api_mode]);
    if stream {
        command.arg("--stream");
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    server.join().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    serde_json::from_str(stdout.lines().last().unwrap()).unwrap()
}

#[test]
fn live_chat_reasoning_loop_is_cut() {
    let line = "I should think about this again and again without end.\n";
    let reasoning = line.repeat(20_000 / line.len() + 1);
    let frames = [
        json!({"choices": [{"index": 0, "delta": {"reasoning_content": reasoning}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "answer"}, "finish_reason": "stop"}]}),
    ];
    let body: String = frames
        .iter()
        .map(|f| format!("data: {f}\n\n"))
        .chain(["data: [DONE]\n\n".to_owned()])
        .collect();
    let reply = run_raw("chat_completions", true, "text/event-stream", body);
    let text = reply["response"].as_str().unwrap();
    assert!(text.contains("Repetition Detected"), "{text}");
    assert!(!text.contains("answer"), "{text}");
}

#[test]
fn runaway_responses_reply_is_discarded_at_stop_scale() {
    for (len, discarded) in [(20_000, true), (4_000, false)] {
        let body =
            json!({"status": "completed", "output": [{"type": "message", "role": "assistant",
            "content": [{"type": "output_text", "text": looped(len)}]}]})
            .to_string();
        let reply = run_raw("codex_responses", false, "application/json", body);
        let text = reply["response"].as_str().unwrap();
        assert_eq!(
            text.contains("so the repeated output was discarded"),
            discarded,
            "{len}"
        );
    }
}
