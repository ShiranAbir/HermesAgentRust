use std::str::FromStr;

use hermes_contracts::{Message, SessionId, ToolCall};
use hermes_runtime::Session;
use hermes_sqlite::SqliteSession;
use rusqlite::Connection;
use serde_json::json;
use tempfile::TempDir;

fn calls(count: usize) -> Message {
    Message::AssistantToolCalls {
        calls: (0..count)
            .map(|index| ToolCall {
                id: format!("c{index}"),
                name: "t".into(),
                arguments: json!({}),
            })
            .collect(),
        content: None,
        reasoning: Vec::new(),
    }
}

fn row(root: &std::path::Path) -> (i64, i64, Option<f64>) {
    Connection::open(root.join("sessions.sqlite3"))
        .unwrap()
        .query_row(
            "SELECT message_count, tool_call_count, started_at FROM session_metadata",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
}

fn tool(id: &str) -> Message {
    Message::Tool {
        tool_call_id: id.into(),
        content: "r".into(),
        effect_disposition: None,
    }
}

#[tokio::test]
async fn appends_maintain_counts_for_new_session() {
    let temp = TempDir::new().unwrap();
    let id = SessionId::from_str("20260103_040506_ab12cd").unwrap();
    let mut session = SqliteSession::open(temp.path().to_path_buf(), id, false)
        .await
        .unwrap();
    session
        .append(&[Message::User {
            content: "go".into(),
        }])
        .await
        .unwrap();
    assert_eq!(row(temp.path()).0, 1);
    session
        .append(&[
            calls(2),
            tool("c0"),
            tool("c1"),
            Message::Assistant {
                content: "done".into(),
                reasoning: Vec::new(),
            },
        ])
        .await
        .unwrap();
    let (messages, tool_calls, started) = row(temp.path());
    assert_eq!((messages, tool_calls), (5, 2));
    assert!(started.is_some());
}

#[tokio::test]
async fn appends_add_to_existing_counts_and_recount_null_counters() {
    let temp = TempDir::new().unwrap();
    let id = SessionId::from_str("20260103_040506_ab12cd").unwrap();
    let mut session = SqliteSession::open(temp.path().to_path_buf(), id, false)
        .await
        .unwrap();
    session.append(&[calls(1)]).await.unwrap();
    let connection = Connection::open(temp.path().join("sessions.sqlite3")).unwrap();
    connection
        .execute(
            "UPDATE session_metadata SET message_count = 40, tool_call_count = 9",
            [],
        )
        .unwrap();
    session.append(&[calls(3)]).await.unwrap();
    let (messages, tool_calls, _) = row(temp.path());
    assert_eq!((messages, tool_calls), (41, 12));
    connection
        .execute(
            "UPDATE session_metadata SET message_count = NULL, tool_call_count = NULL",
            [],
        )
        .unwrap();
    session
        .append(&[Message::User {
            content: "x".into(),
        }])
        .await
        .unwrap();
    let (messages, tool_calls, _) = row(temp.path());
    assert_eq!((messages, tool_calls), (3, 4));
}
