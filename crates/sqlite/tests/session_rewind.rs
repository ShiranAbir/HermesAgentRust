use std::str::FromStr;

use hermes_contracts::{Message, SessionId, ToolCall};
use hermes_runtime::{Session, compaction::Compaction};
use hermes_sqlite::{RewindRefused, SqliteSession};
use rusqlite::Connection;
use serde_json::json;
use tempfile::TempDir;

fn user(text: &str) -> Message {
    Message::User {
        content: text.into(),
    }
}

fn reply(text: &str) -> Message {
    Message::Assistant {
        content: text.into(),
        reasoning: Vec::new(),
    }
}

fn calls(ids: &[&str]) -> Message {
    Message::AssistantToolCalls {
        calls: ids
            .iter()
            .map(|id| ToolCall {
                id: (*id).into(),
                name: "t".into(),
                arguments: json!({}),
            })
            .collect(),
        content: None,
        reasoning: Vec::new(),
    }
}

fn tool(id: &str) -> Message {
    Message::Tool {
        tool_call_id: id.into(),
        content: "r".into(),
        effect_disposition: None,
    }
}

async fn open(temp: &TempDir) -> SqliteSession {
    let id = SessionId::from_str("20260103_040506_ab12cd").unwrap();
    SqliteSession::open(temp.path().to_path_buf(), id, false)
        .await
        .unwrap()
}

fn db(temp: &TempDir) -> Connection {
    Connection::open(temp.path().join("sessions.sqlite3")).unwrap()
}

fn counters(temp: &TempDir) -> (i64, i64, i64) {
    db(temp)
        .query_row(
            "SELECT message_count, tool_call_count, rewind_count FROM session_metadata",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
}

#[tokio::test]
async fn rewind_soft_deletes_last_turn_and_recounts() {
    let temp = TempDir::new().unwrap();
    let mut session = open(&temp).await;
    session
        .append(&[
            user("one"),
            reply("a"),
            user("two"),
            calls(&["c1", "c2"]),
            tool("c1"),
            tool("c2"),
            reply("b"),
        ])
        .await
        .unwrap();
    assert_eq!(counters(&temp), (7, 2, 0));
    let rewound = session.rewind_user_turns(1).await.unwrap();
    assert_eq!(rewound.turns_undone, 1);
    assert_eq!(rewound.removed.len(), 5);
    assert_eq!(rewound.removed[0], user("two"));
    assert_eq!(session.load().await.unwrap(), vec![user("one"), reply("a")]);
    assert_eq!(counters(&temp), (2, 0, 1));
    // The rows stay for audit, flagged inactive.
    let total: i64 = db(&temp)
        .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))
        .unwrap();
    assert_eq!(total, 7);
    // New messages append after the rewound head.
    session.append(&[user("three")]).await.unwrap();
    assert_eq!(session.load().await.unwrap().len(), 3);
    assert_eq!(counters(&temp), (3, 0, 1));
}

#[tokio::test]
async fn rewind_clamps_to_oldest_turn() {
    let temp = TempDir::new().unwrap();
    let mut session = open(&temp).await;
    session
        .append(&[user("one"), reply("a"), user("two"), reply("b")])
        .await
        .unwrap();
    let rewound = session.rewind_user_turns(9).await.unwrap();
    assert_eq!(rewound.turns_undone, 2);
    assert!(session.load().await.unwrap().is_empty());
    assert_eq!(
        session
            .rewind_user_turns(1)
            .await
            .unwrap_err()
            .downcast_ref::<RewindRefused>(),
        Some(&RewindRefused::NoUserMessage)
    );
}

#[tokio::test]
async fn rewind_clears_checkpoint_of_removed_tool_only() {
    let temp = TempDir::new().unwrap();
    let mut session = open(&temp).await;
    session
        .append(&[user("one"), calls(&["c1"])])
        .await
        .unwrap();
    session.start_tool("c1").await.unwrap();
    session.rewind_user_turns(1).await.unwrap();
    assert_eq!(session.started_tool().await.unwrap(), None);

    session
        .append(&[user("two"), calls(&["c2"]), tool("c2"), user("three")])
        .await
        .unwrap();
    // A checkpoint that belongs to a kept message survives.
    session.append(&[calls(&["c3"])]).await.unwrap();
    session.start_tool("c3").await.unwrap();
    // Rewinding "three" and the pending call removes c3 too; kept checkpoint case below.
    let mut other = open_second(&temp).await;
    other
        .append(&[user("x"), calls(&["k1"]), user("y")])
        .await
        .unwrap();
    other.start_tool("k1").await.unwrap();
    other.rewind_user_turns(1).await.unwrap();
    assert_eq!(other.started_tool().await.unwrap().as_deref(), Some("k1"));
}

async fn open_second(temp: &TempDir) -> SqliteSession {
    let id = SessionId::from_str("20260103_040506_ef34ab").unwrap();
    SqliteSession::open(temp.path().to_path_buf(), id, false)
        .await
        .unwrap()
}

#[tokio::test]
async fn rewind_keeps_usage_totals() {
    let temp = TempDir::new().unwrap();
    let mut session = open(&temp).await;
    session.append(&[user("one"), reply("a")]).await.unwrap();
    db(&temp)
        .execute(
            "UPDATE session_metadata SET input_tokens = 40, api_call_count = 2, estimated_cost_usd = 0.5",
            [],
        )
        .unwrap();
    session.rewind_user_turns(1).await.unwrap();
    let usage: (i64, i64, f64) = db(&temp)
        .query_row(
            "SELECT input_tokens, api_call_count, estimated_cost_usd FROM session_metadata",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(usage, (40, 2, 0.5));
}

#[tokio::test]
async fn rewind_after_compaction_boundary_works_and_refuses_inside() {
    let temp = TempDir::new().unwrap();
    let mut session = open(&temp).await;
    session
        .append(&[user("one"), reply("a"), user("two"), reply("b")])
        .await
        .unwrap();
    session
        .save_compaction(&Compaction {
            covered: 2,
            messages: vec![user("summary of one")],
        })
        .await
        .unwrap();
    // "two" lies after the covered prefix: rewindable, compaction stays valid.
    let rewound = session.rewind_user_turns(1).await.unwrap();
    assert_eq!(rewound.removed[0], user("two"));
    let compaction = session.compaction().await.unwrap().unwrap();
    assert_eq!(compaction.covered, 2);
    assert_eq!(session.load().await.unwrap().len(), 2);
    // The only remaining user turn is inside the compacted prefix: refused, nothing changes.
    let error = session.rewind_user_turns(1).await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<RewindRefused>(),
        Some(&RewindRefused::BeforeCompaction)
    );
    assert_eq!(session.load().await.unwrap().len(), 2);
    assert_eq!(counters(&temp).2, 1);
}
