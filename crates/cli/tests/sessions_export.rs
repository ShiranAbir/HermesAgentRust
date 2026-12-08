use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use hermes_contracts::{Message, SessionId};
use hermes_runtime::Session;
use hermes_sqlite::SqliteSession;
use tempfile::TempDir;

fn cli(state: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hermes"))
        .arg("--state-dir")
        .arg(state)
        .arg("--profile")
        .arg("coder")
        .args(arguments)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn seed(state: &Path) -> PathBuf {
    let profile = state.join("profiles").join("coder");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::write(profile.join("config.yaml"), "{}\n").unwrap();
    profile
}

async fn session_with_secret(profile: &Path, id: &str) -> SessionId {
    let id: SessionId = id.parse().unwrap();
    let mut session = SqliteSession::open(profile.to_owned(), id.clone(), false)
        .await
        .unwrap();
    session
        .append(&[Message::User {
            content: format!("use token sk-{} please", "De2f".repeat(6)),
        }])
        .await
        .unwrap();
    id
}

async fn session_with_messages(profile: &Path, id: &str) -> SessionId {
    let id: SessionId = id.parse().unwrap();
    let mut session = SqliteSession::open(profile.to_owned(), id.clone(), false)
        .await
        .unwrap();
    session
        .append(&[
            Message::User {
                content: "hello export".into(),
            },
            Message::Assistant {
                content: "done".into(),
                reasoning: Vec::new(),
            },
        ])
        .await
        .unwrap();
    id
}

#[tokio::test]
async fn exports_json_and_markdown_with_prefix_resolution() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    let id = session_with_messages(&profile, "export-1-abc").await;
    drop(id);

    let json = cli(&state, &["sessions", "export", "--session-id", "export-1"]);
    assert!(
        json.status.success(),
        "{}",
        String::from_utf8_lossy(&json.stderr)
    );
    assert!(stdout(&json).contains("Exported"));
    let path = profile.join("sessions/exports/export-1-abc.json");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("hello export"), "{text}");
    assert!(text.contains("done"), "{text}");

    let output = temporary.path().join("out.md");
    let markdown = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "export-1-abc",
            "--format",
            "md",
            "--output",
            output.to_str().unwrap(),
        ],
    );
    assert!(
        markdown.status.success(),
        "{}",
        String::from_utf8_lossy(&markdown.stderr)
    );
    let text = std::fs::read_to_string(&output).unwrap();
    assert!(text.contains("hello export"), "{text}");
}

#[tokio::test]
async fn missing_sessions_and_bad_formats_fail_with_actionable_text() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    session_with_messages(&profile, "export-2").await;

    let missing = cli(&state, &["sessions", "export", "--session-id", "nope"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("session not found"));

    let format = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "export-2",
            "--format",
            "nope",
        ],
    );
    assert!(!format.status.success());
    assert!(String::from_utf8_lossy(&format.stderr).contains("invalid value"));
}

#[tokio::test]
async fn exports_jsonl_one_line_per_session() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    session_with_messages(&profile, "export-3").await;
    let output = temporary.path().join("out.jsonl");
    let jsonl = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "export-3",
            "--format",
            "jsonl",
            "--output",
            output.to_str().unwrap(),
        ],
    );
    assert!(
        jsonl.status.success(),
        "{}",
        String::from_utf8_lossy(&jsonl.stderr)
    );
    let text = std::fs::read_to_string(&output).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    let line: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(line["id"], "export-3");
    assert!(line["messages"].as_array().is_some(), "{line}");

    session_with_secret(&profile, "export-secret").await;
    let plain = temporary.path().join("plain.jsonl");
    let plain_export = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "export-secret",
            "--format",
            "jsonl",
            "--output",
            plain.to_str().unwrap(),
        ],
    );
    assert!(plain_export.status.success());
    assert!(std::fs::read_to_string(&plain).unwrap().contains("sk-De2f"));

    let redacted_path = temporary.path().join("redacted.jsonl");
    let redacted = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "export-secret",
            "--format",
            "jsonl",
            "--redact",
            "--output",
            redacted_path.to_str().unwrap(),
        ],
    );
    assert!(
        redacted.status.success(),
        "{}",
        String::from_utf8_lossy(&redacted.stderr)
    );
    let text = std::fs::read_to_string(&redacted_path).unwrap();
    assert!(!text.contains("sk-De2f"), "{text}");
    assert!(text.contains("«redacted:sk-…»"), "{text}");
    let line: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(line["id"], "export-secret");
}

async fn session_with_two_prompts(profile: &Path, id: &str) -> SessionId {
    let id: SessionId = id.parse().unwrap();
    let mut session = SqliteSession::open(profile.to_owned(), id.clone(), false)
        .await
        .unwrap();
    session
        .append(&[
            Message::User {
                content: "first prompt".into(),
            },
            Message::Assistant {
                content: "answer".into(),
                reasoning: Vec::new(),
            },
            Message::User {
                content: format!("second prompt sk-{}", "De2f".repeat(6)),
            },
        ])
        .await
        .unwrap();
    id
}

#[tokio::test]
async fn exports_only_user_prompts_as_jsonl_records() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    session_with_messages(&profile, "prompts-1").await;
    session_with_two_prompts(&profile, "prompts-2").await;

    let one = temporary.path().join("one.jsonl");
    let output = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "prompts-1",
            "--format",
            "jsonl",
            "--only",
            "user-prompts",
            "--output",
            one.to_str().unwrap(),
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = std::fs::read_to_string(&one).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    let record: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(record["session_id"], "prompts-1");
    assert_eq!(record["index"], 1);
    assert_eq!(record["role"], "user");
    assert_eq!(record["text"], "hello export");
    assert_eq!(record["created_at"], serde_json::Value::Null);

    let two = temporary.path().join("two.jsonl");
    let output = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "prompts-2",
            "--format",
            "jsonl",
            "--only",
            "user-prompts",
            "--redact",
            "--output",
            two.to_str().unwrap(),
        ],
    );
    assert!(output.status.success());
    let text = std::fs::read_to_string(&two).unwrap();
    assert_eq!(text.lines().count(), 2, "{text}");
    let records = text
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(records[0]["index"], 1);
    assert_eq!(records[1]["index"], 2);
    assert_eq!(records[1]["text"], "second prompt «redacted:sk-…»");
    assert!(!text.contains("sk-De2f"), "{text}");

    let json_path = temporary.path().join("prompts.json");
    let json = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "prompts-1",
            "--format",
            "json",
            "--only",
            "user-prompts",
            "--output",
            json_path.to_str().unwrap(),
        ],
    );
    assert!(
        json.status.success(),
        "{}",
        String::from_utf8_lossy(&json.stderr)
    );
    let records: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&json_path).unwrap()).unwrap();
    assert_eq!(records.as_array().unwrap().len(), 1);
    assert_eq!(records[0]["text"], "hello export");

    let md_path = temporary.path().join("prompts.md");
    let md = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "prompts-1",
            "--format",
            "md",
            "--only",
            "user-prompts",
            "--output",
            md_path.to_str().unwrap(),
        ],
    );
    assert!(md.status.success());
    let text = std::fs::read_to_string(&md_path).unwrap();
    assert!(
        text.contains("# User prompts for session prompts-1"),
        "{text}"
    );
    assert!(text.contains("## 1. timestamp unavailable"), "{text}");
    assert!(text.contains("hello export"), "{text}");

    let html_path = temporary.path().join("prompts.html");
    let html = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "prompts-1",
            "--format",
            "html",
            "--only",
            "user-prompts",
            "--output",
            html_path.to_str().unwrap(),
        ],
    );
    assert!(html.status.success());
    let text = std::fs::read_to_string(&html_path).unwrap();
    assert!(
        text.contains("<h1>User prompts for session prompts-1</h1>"),
        "{text}"
    );
    assert!(text.contains("hello export"), "{text}");
}

#[tokio::test]
async fn jsonl_and_prompt_views_can_write_to_stdout() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    session_with_messages(&profile, "stdout-1").await;

    let jsonl = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "stdout-1",
            "--format",
            "jsonl",
            "--output",
            "-",
        ],
    );
    assert!(
        jsonl.status.success(),
        "{}",
        String::from_utf8_lossy(&jsonl.stderr)
    );
    let text = stdout(&jsonl);
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(!text.contains("Exported"), "{text}");
    let line: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(line["id"], "stdout-1");

    let prompts = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "stdout-1",
            "--format",
            "md",
            "--only",
            "user-prompts",
            "--output",
            "-",
        ],
    );
    assert!(prompts.status.success());
    assert!(
        stdout(&prompts).contains("# User prompts for session stdout-1"),
        "{}",
        stdout(&prompts)
    );

    let unsupported = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "stdout-1",
            "--format",
            "json",
            "--output",
            "-",
        ],
    );
    assert!(!unsupported.status.success());
    assert!(
        String::from_utf8_lossy(&unsupported.stderr)
            .contains("only ported for jsonl or --only user-prompts")
    );
}

#[tokio::test]
async fn bulk_markdown_export_filters_by_age_and_writes_a_manifest() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    session_with_messages(&profile, "bulk-a-abc").await;
    session_with_messages(&profile, "bulk-b-def").await;

    let out = temporary.path().join("bulk");
    let bulk = cli(
        &state,
        &[
            "sessions",
            "export",
            "--format",
            "md",
            "--older-than",
            "0",
            "--output",
            out.to_str().unwrap(),
        ],
    );
    assert!(
        bulk.status.success(),
        "{}",
        String::from_utf8_lossy(&bulk.stderr)
    );
    assert!(
        stdout(&bulk).contains(&format!("Exported 2 session(s) to {}", out.display())),
        "{}",
        stdout(&bulk)
    );
    for id in ["bulk-a-abc", "bulk-b-def"] {
        let path = out.join(format!("{id}.md"));
        assert!(path.is_file(), "{}", path.display());
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("hello export")
        );
    }
    let manifest = std::fs::read_to_string(out.join("manifest.jsonl")).unwrap();
    let rows = manifest
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 2, "{manifest}");
    assert!(rows.iter().any(|row| row["session_id"] == "bulk-a-abc"));
    assert_eq!(rows[0]["message_count"], 2);
    assert_eq!(rows[0]["format"], "md");
    assert_eq!(rows[0]["sha256"].as_str().unwrap().len(), 64);

    let skip = cli(
        &state,
        &[
            "sessions",
            "export",
            "--format",
            "md",
            "--older-than",
            "0",
            "--output",
            out.to_str().unwrap(),
        ],
    );
    assert!(
        skip.status.success(),
        "{}",
        String::from_utf8_lossy(&skip.stderr)
    );
    let text = stdout(&skip);
    assert!(text.contains("Skipping existing export"), "{text}");
    assert!(text.contains("Exported 0 session(s)"), "{text}");

    let forced = cli(
        &state,
        &[
            "sessions",
            "export",
            "--format",
            "md",
            "--older-than",
            "0",
            "--output",
            out.to_str().unwrap(),
            "--force",
        ],
    );
    assert!(
        forced.status.success(),
        "{}",
        String::from_utf8_lossy(&forced.stderr)
    );
    assert!(
        stdout(&forced).contains("Exported 2 session(s)"),
        "{}",
        stdout(&forced)
    );

    let qmd_dir = temporary.path().join("qmd");
    let qmd = cli(
        &state,
        &[
            "sessions",
            "export",
            "--format",
            "qmd",
            "--older-than",
            "0",
            "--output",
            qmd_dir.to_str().unwrap(),
        ],
    );
    assert!(
        qmd.status.success(),
        "{}",
        String::from_utf8_lossy(&qmd.stderr)
    );
    assert!(qmd_dir.join("bulk-a-abc.qmd").is_file());

    let unfiltered = cli(&state, &["sessions", "export", "--format", "md"]);
    assert!(!unfiltered.status.success());
    assert!(
        String::from_utf8_lossy(&unfiltered.stderr)
            .contains("Refusing bulk export without a filter"),
        "{}",
        String::from_utf8_lossy(&unfiltered.stderr)
    );

    let json_bulk = cli(
        &state,
        &[
            "sessions",
            "export",
            "--format",
            "json",
            "--older-than",
            "0",
        ],
    );
    assert!(!json_bulk.status.success());
    assert!(
        String::from_utf8_lossy(&json_bulk.stderr).contains("bulk export requires --session-id"),
        "{}",
        String::from_utf8_lossy(&json_bulk.stderr)
    );
}

#[tokio::test]
async fn bulk_export_supports_dry_run_and_time_filters() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    session_with_messages(&profile, "bulk-a-abc").await;
    session_with_messages(&profile, "bulk-b-def").await;

    let dry_dir = temporary.path().join("dry");
    let dry = cli(
        &state,
        &[
            "sessions",
            "export",
            "--format",
            "md",
            "--older-than",
            "0",
            "--dry-run",
            "--output",
            dry_dir.to_str().unwrap(),
        ],
    );
    assert!(
        dry.status.success(),
        "{}",
        String::from_utf8_lossy(&dry.stderr)
    );
    let text = stdout(&dry);
    assert!(text.contains("Would export 2 session(s)."), "{text}");
    assert!(text.contains("bulk-a-abc"), "{text}");
    assert!(!dry_dir.exists(), "dry-run wrote {}", dry_dir.display());

    let before_dir = temporary.path().join("before");
    let before = cli(
        &state,
        &[
            "sessions",
            "export",
            "--format",
            "md",
            "--before",
            "2999-01-01",
            "--output",
            before_dir.to_str().unwrap(),
        ],
    );
    assert!(
        before.status.success(),
        "{}",
        String::from_utf8_lossy(&before.stderr)
    );
    assert!(
        stdout(&before).contains("Exported 2 session(s)"),
        "{}",
        stdout(&before)
    );
    assert!(before_dir.join("bulk-a-abc.md").is_file());

    let after_dir = temporary.path().join("after");
    let after = cli(
        &state,
        &[
            "sessions",
            "export",
            "--format",
            "md",
            "--after",
            "2000-01-01",
            "--output",
            after_dir.to_str().unwrap(),
        ],
    );
    assert!(
        after.status.success(),
        "{}",
        String::from_utf8_lossy(&after.stderr)
    );
    assert!(
        stdout(&after).contains("Exported 2 session(s)"),
        "{}",
        stdout(&after)
    );

    let invalid = cli(
        &state,
        &[
            "sessions",
            "export",
            "--format",
            "md",
            "--newer-than",
            "not-a-time",
            "--output",
            temporary.path().join("invalid").to_str().unwrap(),
        ],
    );
    assert!(!invalid.status.success());
    assert!(
        String::from_utf8_lossy(&invalid.stderr).contains("Invalid value for --newer-than"),
        "{}",
        String::from_utf8_lossy(&invalid.stderr)
    );
}

#[tokio::test]
async fn qmd_export_deletes_the_session_after_verification() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    session_with_messages(&profile, "delete-a-abc").await;

    let refused = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "delete-a-abc",
            "--format",
            "qmd",
            "--delete-after-verified",
        ],
    );
    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("requires --yes"),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );

    let md_refused = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "delete-a-abc",
            "--format",
            "md",
            "--delete-after-verified",
            "--yes",
        ],
    );
    assert!(!md_refused.status.success());
    assert!(
        String::from_utf8_lossy(&md_refused.stderr).contains("only ported for --format qmd"),
        "{}",
        String::from_utf8_lossy(&md_refused.stderr)
    );

    let output = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "delete-a-abc",
            "--format",
            "qmd",
            "--delete-after-verified",
            "--yes",
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout(&output).contains("Deleted exported session 'delete-a-abc'."),
        "{}",
        stdout(&output)
    );
    let path = profile.join("sessions/exports/delete-a-abc.qmd");
    assert!(path.is_file(), "{}", path.display());
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("hello export")
    );

    let gone = cli(
        &state,
        &["sessions", "export", "--session-id", "delete-a-abc"],
    );
    assert!(!gone.status.success());
    assert!(
        String::from_utf8_lossy(&gone.stderr).contains("session not found"),
        "{}",
        String::from_utf8_lossy(&gone.stderr)
    );
}

#[tokio::test]
async fn export_default_path_sanitizes_a_hostile_session_id() {
    let temporary = TempDir::new().unwrap();
    let state = temporary.path().join("home");
    let profile = seed(&state);
    session_with_messages(&profile, "../escape").await;

    let output = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "../escape",
            "--format",
            "jsonl",
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(profile.join("sessions/exports/_escape.jsonl").exists());
    assert!(!profile.join("sessions/escape.jsonl").exists());
    assert!(!profile.join("escape.jsonl").exists());
}

#[tokio::test]
async fn markdown_has_frontmatter_and_digest_and_refuses_overwrite() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    let profile = seed(&state);
    session_with_messages(&profile, "md-1-abc").await;

    let output = temp.path().join("with space");
    let md = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "md-1-abc",
            "--format",
            "md",
            "--output",
            output.join("out.md").to_str().unwrap(),
        ],
    );
    assert!(
        md.status.success(),
        "{}",
        String::from_utf8_lossy(&md.stderr)
    );
    let text = std::fs::read_to_string(output.join("out.md")).unwrap();
    assert!(text.starts_with("---\n"), "{text}");
    assert!(text.contains("- SHA256 of exported body:"), "{text}");
    assert!(text.contains("- Session id: `md-1-abc`"), "{text}");

    let qmd_path = output.join("out.qmd");
    let first = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "md-1-abc",
            "--format",
            "qmd",
            "--output",
            qmd_path.to_str().unwrap(),
        ],
    );
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let second = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "md-1-abc",
            "--format",
            "qmd",
            "--output",
            qmd_path.to_str().unwrap(),
        ],
    );
    assert!(!second.status.success());
    assert!(
        String::from_utf8_lossy(&second.stderr).contains("Pass --force to overwrite"),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    let forced = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "md-1-abc",
            "--format",
            "qmd",
            "--output",
            qmd_path.to_str().unwrap(),
            "--force",
        ],
    );
    assert!(
        forced.status.success(),
        "{}",
        String::from_utf8_lossy(&forced.stderr)
    );
}

#[tokio::test]
async fn md_export_has_frontmatter_and_qmd_refuses_overwrite_and_paths_with_spaces() {
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("home");
    let profile = seed(&state);
    session_with_messages(&profile, "format-a-abc").await;

    let md = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "format-a-abc",
            "--format",
            "md",
        ],
    );
    assert!(
        md.status.success(),
        "{}",
        String::from_utf8_lossy(&md.stderr)
    );
    let text = std::fs::read_to_string(profile.join("sessions/exports/format-a-abc.md")).unwrap();
    assert!(text.starts_with("---\n"), "{text}");
    assert!(text.contains("- Session id: `format-a-abc`"), "{text}");
    assert!(text.contains("- SHA256 of exported body: `"), "{text}");

    let qmd = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "format-a-abc",
            "--format",
            "qmd",
        ],
    );
    assert!(
        qmd.status.success(),
        "{}",
        String::from_utf8_lossy(&qmd.stderr)
    );
    let again = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "format-a-abc",
            "--format",
            "qmd",
        ],
    );
    assert!(!again.status.success());
    assert!(
        String::from_utf8_lossy(&again.stderr).contains("Export already exists"),
        "{}",
        String::from_utf8_lossy(&again.stderr)
    );
    let forced = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "format-a-abc",
            "--format",
            "qmd",
            "--force",
        ],
    );
    assert!(
        forced.status.success(),
        "{}",
        String::from_utf8_lossy(&forced.stderr)
    );

    let spaced = temp.path().join("space dir/out.md");
    let output = cli(
        &state,
        &[
            "sessions",
            "export",
            "--session-id",
            "format-a-abc",
            "--format",
            "md",
            "--output",
            spaced.to_str().unwrap(),
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(spaced.is_file());
}
