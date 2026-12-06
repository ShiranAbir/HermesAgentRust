#![forbid(unsafe_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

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

/// Serve one canned JSON response per entry and return the request bodies.
fn serve(responses: Vec<Value>) -> (String, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let mut requests = Vec::new();
        for response in responses {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            requests.push(read_request(&socket));
            let body = response.to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        requests
    });
    (base, handle)
}

fn answer() -> Value {
    json!({"choices":[{"message":{"role":"assistant","content":"ok"},"finish_reason":"stop"}]})
}

fn hermes(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_hermes"));
    command
        .env("HERMES_CHAT_COMPLETIONS_API_KEY", "k")
        .arg("--state-dir")
        .arg(home);
    command
}

fn chat(home: &Path, base: &str, extra: &[&str]) -> Output {
    hermes(home)
        .args(["chat", "-q", "Hi", "--model", "test", "--base-url", base])
        .args(["--api-mode", "chat_completions", "--json"])
        .args(extra)
        .output()
        .unwrap()
}

fn interactive_resume(home: &Path, base: &str, id: &str) -> Output {
    let mut child = hermes(home)
        .args([
            "chat",
            "--model",
            "test",
            "--base-url",
            base,
            "--api-mode",
            "chat_completions",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(format!("/resume {id}\nContinue the resumed session\n/exit\n").as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn system(request: &Value) -> String {
    request["messages"][0]["content"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn db(home: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(home.join("sessions.sqlite3")).unwrap()
}

fn only_session(home: &Path) -> String {
    db(home)
        .query_row("SELECT session_id FROM session_metadata", [], |row| {
            row.get(0)
        })
        .unwrap()
}

fn stored_prompt(home: &Path, id: &str) -> Option<String> {
    db(home)
        .query_row(
            "SELECT system_prompt FROM session_metadata WHERE session_id = ?1",
            [id],
            |row| row.get(0),
        )
        .unwrap()
}

fn seed(home: &Path) {
    std::fs::write(home.join("SOUL.md"), "PERSONA_ONE\n").unwrap();
    std::fs::create_dir_all(home.join("memories")).unwrap();
    std::fs::write(home.join("memories/MEMORY.md"), "Fact A").unwrap();
}

#[test]
fn a_new_session_persists_its_prompt_and_a_resume_reuses_it() {
    let home = tempfile::tempdir().unwrap();
    seed(home.path());
    let (base, server) = serve(vec![answer()]);
    assert!(chat(home.path(), &base, &[]).status.success());
    let first = system(&server.join().unwrap()[0]);
    assert!(first.starts_with("PERSONA_ONE") && first.contains("Fact A"));
    let id = only_session(home.path());
    assert_eq!(
        stored_prompt(home.path(), &id).as_deref(),
        Some(first.as_str())
    );

    // Edits after the first turn never reach the resumed session.
    std::fs::write(home.path().join("SOUL.md"), "PERSONA_TWO").unwrap();
    std::fs::write(home.path().join("memories/MEMORY.md"), "Fact B").unwrap();
    let (base, server) = serve(vec![answer()]);
    assert!(
        chat(home.path(), &base, &["--resume", &id])
            .status
            .success()
    );
    assert_eq!(system(&server.join().unwrap()[0]), first);

    // A new session assembles a fresh prompt.
    let (base, server) = serve(vec![answer()]);
    assert!(chat(home.path(), &base, &[]).status.success());
    let fresh = system(&server.join().unwrap()[0]);
    assert!(fresh.starts_with("PERSONA_TWO") && fresh.contains("Fact B"));
}

#[test]
fn repl_resume_replaces_the_startup_session_prompt_with_the_target_prompt() {
    let home = tempfile::tempdir().unwrap();
    seed(home.path());
    let (base, server) = serve(vec![answer()]);
    assert!(chat(home.path(), &base, &[]).status.success());
    let target_prompt = system(&server.join().unwrap()[0]);
    let id = only_session(home.path());

    std::fs::write(home.path().join("SOUL.md"), "PERSONA_CURRENT\n").unwrap();
    let (base, server) = serve(vec![answer()]);
    let resumed = interactive_resume(home.path(), &base, &id);
    assert!(
        resumed.status.success(),
        "{}",
        String::from_utf8_lossy(&resumed.stderr)
    );
    let request = server.join().unwrap().remove(0);
    assert_eq!(system(&request), target_prompt);
    assert!(String::from_utf8_lossy(&resumed.stdout).contains("ok"));
}

#[test]
fn a_session_without_a_stored_prompt_rebuilds_and_persists_it() {
    let home = tempfile::tempdir().unwrap();
    seed(home.path());
    let (base, server) = serve(vec![answer()]);
    assert!(chat(home.path(), &base, &[]).status.success());
    server.join().unwrap();
    let id = only_session(home.path());
    db(home.path())
        .execute("UPDATE session_metadata SET system_prompt = ''", [])
        .unwrap();
    std::fs::write(home.path().join("SOUL.md"), "PERSONA_TWO").unwrap();
    let (base, server) = serve(vec![answer()]);
    assert!(
        chat(home.path(), &base, &["--resume", &id])
            .status
            .success()
    );
    let rebuilt = system(&server.join().unwrap()[0]);
    assert!(rebuilt.starts_with("PERSONA_TWO"));
    assert_eq!(
        stored_prompt(home.path(), &id).as_deref(),
        Some(rebuilt.as_str())
    );
}

#[test]
fn a_row_with_only_the_legacy_memory_snapshot_keeps_that_memory() {
    let home = tempfile::tempdir().unwrap();
    seed(home.path());
    let (base, server) = serve(vec![answer()]);
    assert!(chat(home.path(), &base, &[]).status.success());
    server.join().unwrap();
    let id = only_session(home.path());
    db(home.path())
        .execute(
            "UPDATE session_metadata SET system_prompt = NULL, memory_snapshot = 'LEGACY_BLOCK'",
            [],
        )
        .unwrap();
    std::fs::write(home.path().join("memories/MEMORY.md"), "Fact B").unwrap();
    let (base, server) = serve(vec![answer()]);
    assert!(
        chat(home.path(), &base, &["--resume", &id])
            .status
            .success()
    );
    let rebuilt = system(&server.join().unwrap()[0]);
    assert!(rebuilt.contains("LEGACY_BLOCK") && !rebuilt.contains("Fact B"));
    assert_eq!(
        stored_prompt(home.path(), &id).as_deref(),
        Some(rebuilt.as_str())
    );
}

#[test]
fn an_imported_session_resumes_with_its_original_python_prompt() {
    let home = tempfile::tempdir().unwrap();
    seed(home.path());
    let source = home.path().join("python.sqlite3");
    let connection = rusqlite::Connection::open(&source).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, source TEXT NOT NULL, started_at REAL NOT NULL,
                 parent_session_id TEXT, ended_at REAL, system_prompt TEXT);
             CREATE TABLE messages (id INTEGER PRIMARY KEY, session_id TEXT NOT NULL, role TEXT NOT NULL,
                 content TEXT, tool_call_id TEXT, tool_calls TEXT, tool_name TEXT);
             INSERT INTO sessions VALUES ('20260103_040506_ab12cd', 'cli', 1.0, NULL, NULL,
                 'PYTHON_ORIGINAL_PROMPT');
             INSERT INTO messages(session_id, role, content) VALUES
                 ('20260103_040506_ab12cd', 'user', 'earlier'),
                 ('20260103_040506_ab12cd', 'assistant', 'reply');
             PRAGMA journal_mode = DELETE;",
        )
        .unwrap();
    drop(connection);
    let imported = hermes(home.path())
        .args(["import-session", "--source"])
        .arg(&source)
        .args(["--session", "20260103_040506_ab12cd"])
        .output()
        .unwrap();
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    let (base, server) = serve(vec![answer()]);
    let output = chat(home.path(), &base, &["--resume", "20260103_040506_ab12cd"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(system(&server.join().unwrap()[0]), "PYTHON_ORIGINAL_PROMPT");
}

#[test]
fn a_cron_run_persists_the_prompt_it_sent() {
    let home = tempfile::tempdir().unwrap();
    seed(home.path());
    let (base, server) = serve(vec![answer()]);
    std::fs::write(
        home.path().join("config.yaml"),
        format!("model:\n  default: test\n  base_url: {base}\n"),
    )
    .unwrap();
    std::fs::create_dir_all(home.path().join("cron")).unwrap();
    std::fs::write(
        home.path().join("cron/jobs.json"),
        json!({"jobs": [{"id":"job", "prompt":"hello", "enabled":true,
            "schedule":{"kind":"once", "run_at":"2030-01-01T10:00:00Z"},
            "next_run_at":"2030-01-01T12:00:00+02:00"}]})
        .to_string(),
    )
    .unwrap();
    let output = hermes(home.path())
        .args(["cron", "run", "job", "--confirm-python-scheduler-stopped"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let sent = system(&server.join().unwrap()[0]);
    assert!(sent.starts_with("PERSONA_ONE") && sent.contains("Fact A"));
    let (id, stored): (String, Option<String>) = db(home.path())
        .query_row(
            "SELECT session_id, system_prompt FROM session_metadata WHERE session_id LIKE 'cron-%'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(id.starts_with("cron-"));
    assert_eq!(stored.as_deref(), Some(sent.as_str()));
}

#[test]
fn the_skills_index_joins_the_persisted_prompt_and_is_reused_after_skills_change() {
    let home = tempfile::tempdir().unwrap();
    seed(home.path());
    let skill = home.path().join("skills/ops/deploy");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: deploy\ndescription: Ship it.\n---\nSteps\n",
    )
    .unwrap();
    let (base, server) = serve(vec![answer()]);
    assert!(
        chat(home.path(), &base, &["--toolset", "skills"])
            .status
            .success()
    );
    let requests = server.join().unwrap();
    let first = system(&requests[0]);
    assert!(first.contains("<available_skills>\n  - deploy: Ship it.\n</available_skills>"));
    assert!(first.find("## Skills").unwrap() < first.find("Fact A").unwrap());
    let names: Vec<&str> = requests[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["skills_list", "skill_view", "skill_manage"]);
    let id = only_session(home.path());
    assert_eq!(
        stored_prompt(home.path(), &id).as_deref(),
        Some(first.as_str())
    );

    // Without the toolset no index is offered.
    let (base, server) = serve(vec![answer()]);
    assert!(
        chat(home.path(), &base, &["--toolset", "todo"])
            .status
            .success()
    );
    assert!(!system(&server.join().unwrap()[0]).contains("## Skills"));
}
