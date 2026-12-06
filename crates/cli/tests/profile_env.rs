//! The selected profile's `.env` feeds provider credentials; other profiles' files never do.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

fn serve_once() -> (String, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(socket.try_clone().unwrap());
        let mut headers = Vec::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let line = line.trim_end().to_owned();
            if line.is_empty() {
                break;
            }
            headers.push(line);
        }
        let length = headers
            .iter()
            .find_map(|header| {
                header
                    .to_ascii_lowercase()
                    .strip_prefix("content-length: ")
                    .map(str::to_owned)
            })
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        let mut request = vec![0; length];
        reader.read_exact(&mut request).unwrap();
        let body = r#"{"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Hello"}]}]}"#;
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        headers
    });
    (base, server)
}

fn chat(
    state: &Path,
    profile: &str,
    base: &str,
    process_key: Option<&str>,
) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hermes"));
    command.env_remove("HERMES_RESPONSES_API_KEY");
    if let Some(key) = process_key {
        command.env("HERMES_RESPONSES_API_KEY", key);
    }
    command
        .arg("--state-dir")
        .arg(state)
        .args(["--profile", profile])
        .args(["chat", "-q", "Hi", "--model", "test", "--base-url", base])
        .args(["--api-mode", "codex_responses"])
        .output()
        .unwrap()
}

fn make_profile(state: &Path, name: &str, env: &str) {
    let dir = state.join("profiles").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.yaml"), "{}\n").unwrap();
    std::fs::write(dir.join(".env"), env).unwrap();
}

#[test]
fn profile_dotenv_key_beats_process_env_and_never_prints() {
    let home = tempfile::tempdir().unwrap();
    make_profile(
        home.path(),
        "alpha",
        "HERMES_RESPONSES_API_KEY=alpha-file-key\n",
    );
    make_profile(
        home.path(),
        "bravo",
        "HERMES_RESPONSES_API_KEY=bravo-file-key\n",
    );

    let (base, server) = serve_once();
    let output = chat(home.path(), "alpha", &base, Some("shell-key"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let headers = server.join().unwrap();
    assert!(
        headers
            .iter()
            .any(|h| h == "authorization: Bearer alpha-file-key")
    );
    let all = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(!all.contains("alpha-file-key") && !all.contains("bravo-file-key"));
}

#[test]
fn another_profiles_dotenv_never_supplies_a_key() {
    let home = tempfile::tempdir().unwrap();
    make_profile(home.path(), "alpha", "# no credentials\nBROKEN LINE\n=x\n");
    make_profile(
        home.path(),
        "bravo",
        "HERMES_RESPONSES_API_KEY=bravo-file-key\n",
    );

    let (base, server) = serve_once();
    let output = chat(home.path(), "alpha", &base, None);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let headers = server.join().unwrap();
    assert!(
        headers
            .iter()
            .all(|h| !h.to_ascii_lowercase().starts_with("authorization:"))
    );
}
