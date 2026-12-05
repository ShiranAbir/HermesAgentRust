#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use hermes_contracts::{Message, ModelReply, SessionId, ToolCall, TurnEvent};
use hermes_runtime::{
    AdapterError, ApprovalDecision, Model, Session, TextOutput, ToolDispatcher, ToolEffect,
    ToolPreparation, TurnError, TurnInput, TurnLimits, run_turn,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

type History = Arc<Mutex<Vec<Message>>>;

struct Store(SessionId, History);

#[async_trait]
impl Session for Store {
    fn id(&self) -> &SessionId {
        &self.0
    }

    async fn load(&self) -> Result<Vec<Message>, AdapterError> {
        Ok(self.1.lock().unwrap().clone())
    }

    async fn append(&mut self, messages: &[Message]) -> Result<(), AdapterError> {
        self.1.lock().unwrap().extend_from_slice(messages);
        Ok(())
    }

    async fn started_tool(&self) -> Result<Option<String>, AdapterError> {
        Ok(None)
    }

    async fn start_tool(&mut self, _: &str) -> Result<(), AdapterError> {
        unreachable!("replay-safe tools do not checkpoint")
    }

    async fn finish_tool(&mut self, _: &Message) -> Result<(), AdapterError> {
        unreachable!("replay-safe tools do not checkpoint")
    }
}

struct OneCallModel(usize);

#[async_trait]
impl Model for OneCallModel {
    async fn reply(
        &mut self,
        _: &[Message],
        _: &mut TextOutput<'_>,
    ) -> Result<ModelReply, AdapterError> {
        self.0 += 1;
        assert_eq!(self.0, 1, "budget must stop before another model request");
        Ok(ModelReply::ToolCalls {
            reasoning: Vec::new(),
            calls: vec![ToolCall {
                id: "call_1".into(),
                name: "echo".into(),
                arguments: serde_json::json!({"text":"saved"}),
            }],
            content: None,
        })
    }
}

struct EchoTool;

#[async_trait]
impl ToolDispatcher for EchoTool {
    fn prepare(&self, _: &ToolCall) -> Result<ToolPreparation, AdapterError> {
        Ok(ToolPreparation::Ready(ToolEffect::ReplaySafe))
    }

    async fn approve_external(&self, _: &SessionId, _: &ToolCall) -> ApprovalDecision {
        ApprovalDecision::Unavailable
    }

    async fn invoke(&self, _: &ToolCall, _: &[Message]) -> Result<String, AdapterError> {
        Ok("saved".into())
    }
}

#[tokio::test]
async fn exhaustion_after_tool_result_preserves_durable_history_without_another_model_call() {
    let history = History::default();
    let mut session = Store(SessionId::new_interactive(), history.clone());
    let mut model = OneCallModel(0);
    let (events, _receiver) = mpsc::channel::<TurnEvent>(16);
    let result = run_turn(
        &mut session,
        &mut model,
        &EchoTool,
        TurnInput::New("question".into()),
        events,
        CancellationToken::new(),
        TurnLimits {
            max_model_calls: 1,
            timeout: Duration::from_secs(5),
            compaction: None,
        },
    )
    .await;

    assert!(matches!(result, Err(TurnError::Budget)));
    assert_eq!(model.0, 1);
    assert_eq!(
        history.lock().unwrap().as_slice(),
        &[
            Message::User {
                content: "question".into(),
            },
            Message::AssistantToolCalls {
                reasoning: Vec::new(),
                calls: vec![ToolCall {
                    id: "call_1".into(),
                    name: "echo".into(),
                    arguments: serde_json::json!({"text":"saved"}),
                }],
                content: None,
            },
            Message::Tool {
                tool_call_id: "call_1".into(),
                content: "saved".into(),
                effect_disposition: None,
            },
        ]
    );
}
