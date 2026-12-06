#![forbid(unsafe_code)]

//! Interactive `/model` with `--provider`, `--global`, `--once` and `reset`, against loopback
//! servers only.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::tempdir;

struct Seen {
    headers: String,
    body: Value,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    fn last_user_text(&self) -> String {
        self.body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|message| message["role"] == "user")
            .and_then(|message| message["content"].as_str())
            .unwrap_or_default()
            .to_owned()
    }
}

fn server(count: usize) -> (SocketAddr, JoinHandle<Vec<Seen>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let task = thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..count {
            let started = Instant::now();
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::WouldBlock
                            && started.elapsed() < Duration::from_secs(20) =>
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
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&chunk[..n]);
                if let Some(i) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    break i + 4;
                }
            };
            let head = String::from_utf8_lossy(&bytes[..header_end]).into_owned();
            let length = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap();
            while bytes.len() < header_end + length {
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&chunk[..n]);
            }
            seen.push(Seen {
                headers: head,
                body: serde_json::from_slice(&bytes[header_end..]).unwrap(),
            });
            let body = json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"done"}}]})
                .to_string();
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

fn chat(state: &Path, stdin: &str) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hermes"));
    command.env_clear();
    #[cfg(windows)]
    for name in ["SystemRoot", "TEMP", "TMP", "USERPROFILE"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let mut child = command
        .env("HERMES_CHAT_COMPLETIONS_API_KEY", "default-key")
        .arg("--state-dir")
        .arg(state)
        .arg("chat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && !stderr.contains("Error:"),
        "{stderr}"
    );
    output
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn provider_switch_routes_to_the_custom_entry_and_notes_the_switch() {
    let (alt, task) = server(2);
    let state = tempdir().unwrap();
    std::fs::write(
        state.path().join("config.yaml"),
        format!(
            "model:\n  default: first\n  base_url: http://127.0.0.1:9/v1\ncustom_providers:\n  - name: alt\n    base_url: http://{alt}/v1\n    api_key: alt-secret-key\n"
        ),
    )
    .unwrap();
    let output = chat(
        state.path(),
        "/model m2 --provider alt\nhello\nagain\n/status\n",
    );
    let seen = task.join().unwrap();
    assert_eq!(seen[0].body["model"], "m2");
    assert_eq!(
        seen[0].header("authorization"),
        Some("Bearer alt-secret-key")
    );
    let text = seen[0].last_user_text();
    assert!(
        text.contains("[Note: model was just switched from first to m2 via alt. Adjust your self-identification accordingly.]")
            && text.ends_with("hello"),
        "{text}"
    );
    // The note is API-local: the next request replays history without it.
    let replay = seen[1].body.to_string();
    assert!(
        replay.contains("hello") && !replay.contains("just switched"),
        "{replay}"
    );
    assert_eq!(seen[1].last_user_text(), "again");
    let out = stdout(&output);
    assert!(out.contains("  \u{2713} Model switched: m2"), "{out}");
    assert!(out.contains("    Provider: alt"), "{out}");
    assert!(out.contains("(session only"), "{out}");
    assert!(out.contains("Model: m2 (alt)"), "{out}");
    assert!(out.contains("Context: "), "{out}");
    let db = rusqlite::Connection::open(state.path().join("sessions.sqlite3")).unwrap();
    let (model, config): (String, String) = db
        .query_row(
            "SELECT model, model_config FROM session_metadata WHERE model = 'm2'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(model, "m2");
    let config: Value = serde_json::from_str(&config).unwrap();
    assert_eq!(config["provider"], "alt");
    assert_eq!(config["gateway_runtime"]["model"], "m2");
}

#[test]
fn global_switch_persists_and_session_switch_then_reset_returns_to_config() {
    let (base, task) = server(3);
    let state = tempdir().unwrap();
    std::fs::write(
        state.path().join("config.yaml"),
        format!("# keep\nmodel:\n  default: first\n  base_url: http://{base}/v1\n"),
    )
    .unwrap();
    let output = chat(
        state.path(),
        "/model temp --session\none\n/model reset\ntwo\n/model forever --global\nthree\n",
    );
    let seen = task.join().unwrap();
    assert_eq!(seen[0].body["model"], "temp");
    assert_eq!(seen[1].body["model"], "first");
    assert_eq!(seen[2].body["model"], "forever");
    let out = stdout(&output);
    assert!(out.contains("    Saved to config.yaml"), "{out}");
    let config = std::fs::read_to_string(state.path().join("config.yaml")).unwrap();
    assert!(
        config.starts_with("# keep\nmodel:\n  default: forever\n"),
        "{config}"
    );
}

#[test]
fn once_switch_applies_to_one_turn_only() {
    let (base, task) = server(2);
    let state = tempdir().unwrap();
    std::fs::write(
        state.path().join("config.yaml"),
        format!("model:\n  default: first\n  base_url: http://{base}/v1\n"),
    )
    .unwrap();
    let output = chat(state.path(), "/model flash --once\none\ntwo\n");
    let seen = task.join().unwrap();
    assert_eq!(seen[0].body["model"], "flash");
    assert!(seen[0].last_user_text().contains("next turn only"));
    assert_eq!(seen[1].body["model"], "first");
    assert!(!seen[1].last_user_text().contains("[Note:"));
    assert!(
        stdout(&output).contains("(next turn only \u{2014} restores after one response)"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn provider_reset_restores_the_configured_custom_route() {
    let (alt, task) = server(2);
    let state = tempdir().unwrap();
    std::fs::write(
        state.path().join("config.yaml"),
        format!(
            "model:\n  default: first\n  provider: alt\ncustom_providers:\n  - name: alt\n    base_url: http://{alt}/v1\n    api_key: alt-key-1234\n"
        ),
    )
    .unwrap();
    chat(
        state.path(),
        "/model temp --once\none\n/model temp2\n/model reset\ntwo\n",
    );
    let seen = task.join().unwrap();
    assert_eq!(seen[0].body["model"], "temp");
    assert_eq!(seen[1].body["model"], "first");
    assert_eq!(seen[1].header("authorization"), Some("Bearer alt-key-1234"));
}

#[test]
fn builtin_provider_alias_routes_and_global_replaces_stale_route_keys() {
    let (or, task) = server(1);
    let state = tempdir().unwrap();
    std::fs::write(
        state.path().join(".env"),
        format!("OPENROUTER_API_KEY=or-secret-key\nOPENROUTER_BASE_URL=http://{or}/v1\n"),
    )
    .unwrap();
    std::fs::write(
        state.path().join("config.yaml"),
        "model:\n  default: first\n  base_url: http://127.0.0.1:9/v1\n  api_mode: anthropic_messages\n  api_key: stale-inline\n",
    )
    .unwrap();
    let output = chat(
        state.path(),
        "/model vendor/m3 --provider openai --global\nhello\n",
    );
    let seen = task.join().unwrap();
    assert_eq!(seen[0].body["model"], "vendor/m3");
    assert_eq!(
        seen[0].header("authorization"),
        Some("Bearer or-secret-key")
    );
    let out = stdout(&output);
    assert!(out.contains("    Provider: openrouter"), "{out}");
    assert!(out.contains("    Saved to config.yaml"), "{out}");
    let config = std::fs::read_to_string(state.path().join("config.yaml")).unwrap();
    assert!(config.contains("default: vendor/m3"), "{config}");
    assert!(config.contains("provider: openrouter"), "{config}");
    assert!(
        config.contains(&format!("base_url: http://{or}/v1")),
        "{config}"
    );
    assert!(config.contains("api_mode: chat_completions"), "{config}");
    assert!(
        !config.contains("stale-inline") && !config.contains("anthropic_messages"),
        "{config}"
    );
}

#[test]
fn unknown_builtin_provider_and_missing_key_are_refused() {
    let state = tempdir().unwrap();
    std::fs::write(
        state.path().join("config.yaml"),
        "model:\n  default: first\n  base_url: http://127.0.0.1:9/v1\n",
    )
    .unwrap();
    let output = chat(
        state.path(),
        "/model m --provider nope\n/model m --provider claude\n",
    );
    let out = stdout(&output);
    assert!(out.contains("Unknown provider 'nope'"), "{out}");
    assert!(
        out.contains("No credentials found for provider 'anthropic'"),
        "{out}"
    );
}

#[test]
fn persist_switch_by_default_saves_a_plain_switch() {
    let (base, task) = server(1);
    let state = tempdir().unwrap();
    std::fs::write(
        state.path().join("config.yaml"),
        format!("model:\n  default: first\n  persist_switch_by_default: true\n  base_url: http://{base}/v1\n"),
    )
    .unwrap();
    let output = chat(state.path(), "/model second\nhi\n");
    let seen = task.join().unwrap();
    assert_eq!(seen[0].body["model"], "second");
    assert!(stdout(&output).contains("    Saved to config.yaml"));
    let config = std::fs::read_to_string(state.path().join("config.yaml")).unwrap();
    assert!(config.contains("default: second"), "{config}");
}
