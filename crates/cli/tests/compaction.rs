#![forbid(unsafe_code)]

use std::path::Path;
use std::process::{Command, Output};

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
        json!([{"summary": "## Historical Task Snapshot\nSCRIPTED SUMMARY"}, reply("answer 5")]),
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
