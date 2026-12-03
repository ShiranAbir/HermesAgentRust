#![forbid(unsafe_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::thread;
use std::time::Duration;

#[test]
fn custom_provider_ignores_ambient_openai_key() {
    let home = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(&socket);
        let headers: Vec<_> = (&mut reader)
            .lines()
            .map_while(Result::ok)
            .take_while(|line| !line.is_empty())
            .collect();
        assert_eq!(headers[0], "POST /v1/chat/completions HTTP/1.1");
        assert!(
            headers
                .iter()
                .all(|line| !line.to_ascii_lowercase().starts_with("authorization:"))
        );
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
        let request: serde_json::Value = serde_json::from_slice(&request).unwrap();
        assert_eq!(request["messages"][0]["content"], "Hi");
        assert_eq!(request["stream"], false);
        assert!(request.get("tools").is_none());
        let body = r#"{"choices":[{"finish_reason":"STOP","message":{"role":"assistant","content":"Hello","tool_calls":null}}]}"#;
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });
    let output = Command::new(env!("CARGO_BIN_EXE_hermes"))
        .env("OPENAI_API_KEY", "unrelated-test-key")
        .env_remove("HERMES_CHAT_COMPLETIONS_API_KEY")
        .arg("--state-dir")
        .arg(home.path())
        .args(["chat", "-q", "Hi", "--model", "test", "--base-url", &base])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, b"Hello\n");
    server.join().unwrap();
}
