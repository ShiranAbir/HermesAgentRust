#![forbid(unsafe_code)]

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use hermes_contracts::{EffectDisposition, Message, ModelReply, SessionId, ToolCall};
use hermes_runtime::{
    AdapterError, Model, Session, TextOutput, ToolDispatcher, ToolEffect, TurnInput, TurnLimits,
    run_turn,
};
use hermes_sqlite::SqliteSession;
use rusqlite::Connection;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

struct ModelStep {
    expected: Vec<Message>,
    reply: Option<ModelReply>,
}

#[async_trait]
impl Model for ModelStep {
    async fn reply(
        &mut self,
        messages: &[Message],
        _: &mut TextOutput<'_>,
    ) -> Result<ModelReply, AdapterError> {
        assert_eq!(messages, self.expected);
        Ok(self.reply.take().expect("unexpected model request"))
    }
}

struct ExternalTool {
    log: PathBuf,
    cancel_after_invoking: Option<CancellationToken>,
}

#[async_trait]
impl ToolDispatcher for ExternalTool {
    fn validate(&self, _: &ToolCall) -> Result<ToolEffect, AdapterError> {
        Ok(ToolEffect::External)
    }

    async fn invoke(&self, call: &ToolCall, _: &[Message]) -> Result<String, AdapterError> {
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log)?;
        writeln!(log, "{}", call.id)?;
        if let Some(cancel) = &self.cancel_after_invoking {
            cancel.cancel();
            std::future::pending::<()>().await;
        }
        Ok(format!("completed {}", call.id))
    }
}

fn call(id: &str) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: "write_file".into(),
        arguments: serde_json::json!({}),
    }
}

fn limits() -> TurnLimits {
    TurnLimits {
        max_model_calls: 2,
        timeout: Duration::from_secs(5),
    }
}

#[tokio::test]
async fn recovery_after_cancellation_or_failed_result_commit() {
    for cancel_during_call in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_path_buf();
        let id = SessionId::new_interactive();
        let mut session = SqliteSession::open(root.clone(), id.clone(), false)
            .await
            .unwrap();
        let database = Connection::open(root.join("sessions.sqlite3")).unwrap();
        if !cancel_during_call {
            // Abort between deleting the checkpoint and saving the result.
            database
                .execute_batch(
                    "CREATE TRIGGER fail_tool_result BEFORE INSERT ON messages
                     WHEN json_extract(NEW.payload, '$.role') = 'tool'
                     BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
                )
                .unwrap();
        }
        let log = root.join("external.log");
        let cancel = CancellationToken::new();
        let (events, _receiver) = mpsc::channel(16);
        let user = Message::User {
            content: "hello".into(),
        };
        let calls = vec![call("started"), call("waiting")];
        let mut model = ModelStep {
            expected: vec![user.clone()],
            reply: Some(ModelReply::ToolCalls {
                calls: calls.clone(),
            }),
        };
        let result = run_turn(
            &mut session,
            &mut model,
            &ExternalTool {
                log: log.clone(),
                cancel_after_invoking: cancel_during_call.then_some(cancel.clone()),
            },
            TurnInput::New("hello".into()),
            events.clone(),
            cancel,
            limits(),
        )
        .await;
        let error = result.err().unwrap().to_string();
        if cancel_during_call {
            assert_eq!(error, "turn cancelled");
        } else {
            assert!(error.contains("save tool result failed: injected failure"));
            database
                .execute_batch("DROP TRIGGER fail_tool_result")
                .unwrap();
        }
        drop(database);
        drop(session);

        let mut reopened = SqliteSession::open(root, id, true).await.unwrap();
        let mut expected = vec![user, Message::AssistantToolCalls { calls }];
        assert_eq!(reopened.load().await.unwrap(), expected);
        assert_eq!(
            reopened.started_tool().await.unwrap().as_deref(),
            Some("started")
        );
        assert_eq!(fs::read_to_string(&log).unwrap(), "started\n");
        expected.extend([
            Message::Tool {
                tool_call_id: "started".into(),
                content: "[Orphan recovery: this tool may have executed before Hermes stopped; its effect is UNKNOWN. Inspect current state before retrying.]".into(),
                effect_disposition: Some(EffectDisposition::Unknown),
            },
            Message::Tool {
                tool_call_id: "waiting".into(),
                content: "completed waiting".into(),
                effect_disposition: None,
            },
        ]);
        let committed = run_turn(
            &mut reopened,
            &mut ModelStep {
                expected: expected.clone(),
                reply: Some(ModelReply::Text {
                    chunks: vec!["done".into()],
                }),
            },
            &ExternalTool {
                log: log.clone(),
                cancel_after_invoking: None,
            },
            TurnInput::Retry,
            events,
            CancellationToken::new(),
            limits(),
        )
        .await
        .unwrap();
        assert_eq!(committed.response, "done");
        assert_eq!(fs::read_to_string(log).unwrap(), "started\nwaiting\n");
        assert_eq!(reopened.started_tool().await.unwrap(), None);
        expected.push(Message::Assistant {
            content: "done".into(),
        });
        assert_eq!(reopened.load().await.unwrap(), expected);
    }
}
