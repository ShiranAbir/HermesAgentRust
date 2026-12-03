#![forbid(unsafe_code)]

use std::collections::HashSet;
use std::error::Error;
use std::time::Duration;

use async_trait::async_trait;
use hermes_contracts::{Message, ModelReply, SessionId, ToolCall, TurnEvent};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub type AdapterError = Box<dyn Error + Send + Sync>;

#[async_trait]
pub trait Model: Send {
    /// Adapters may send live text via output before returning any remaining text chunks.
    /// A failed result discards the accumulated candidate from durable history.
    async fn reply(
        &mut self,
        messages: &[Message],
        output: &mut TextOutput<'_>,
    ) -> Result<ModelReply, AdapterError>;
}

/// Collects live text deltas while forwarding them to the turn renderer.
pub struct TextOutput<'a> {
    events: &'a mpsc::Sender<TurnEvent>,
    response: String,
}

impl TextOutput<'_> {
    pub async fn push(&mut self, delta: String) -> Result<(), TurnError> {
        if !delta.is_empty() {
            self.response.push_str(&delta);
            emit(self.events, TurnEvent::Text { delta }).await?;
        }
        Ok(())
    }
}

#[async_trait]
/// Fixture-only dispatch. Implementations must be deterministic and have no external effects.
/// Real tools need a durable execution checkpoint and a separate dispatcher.
pub trait FixtureTool: Sync {
    async fn invoke(&self, call: &ToolCall) -> Result<String, AdapterError>;
}

/// A store provides one active writer lease per session.
#[async_trait]
pub trait Session: Sync {
    fn id(&self) -> &SessionId;
    async fn load(&self) -> Result<Vec<Message>, AdapterError>;
    async fn append(&mut self, messages: &[Message]) -> Result<(), AdapterError>;
}

#[derive(Debug, thiserror::Error)]
pub enum TurnError {
    #[error("turn cancelled")]
    Cancelled,
    #[error("turn deadline exceeded")]
    Deadline,
    #[error("there is no unanswered user input to retry")]
    NoPendingInput,
    #[error("turn exceeded its model call budget")]
    Budget,
    #[error("model returned an empty response")]
    Empty,
    #[error("model returned an empty tool batch or an invalid tool call ID")]
    InvalidCall,
    #[error("{operation} failed: {source}")]
    Adapter {
        operation: &'static str,
        #[source]
        source: AdapterError,
    },
}

fn adapter(operation: &'static str) -> impl FnOnce(AdapterError) -> TurnError {
    move |source| TurnError::Adapter { operation, source }
}

pub struct TurnLimits {
    pub max_model_calls: usize,
    pub timeout: Duration,
}

pub enum TurnInput {
    New(String),
    Retry,
}

pub struct CommittedTurn {
    pub session_id: SessionId,
    pub response: String,
}

pub async fn run_turn(
    session: &mut impl Session,
    model: &mut impl Model,
    tools: &impl FixtureTool,
    input: TurnInput,
    events: mpsc::Sender<TurnEvent>,
    cancel: CancellationToken,
    limits: TurnLimits,
) -> Result<CommittedTurn, TurnError> {
    let deadline = tokio::time::sleep(limits.timeout);
    tokio::pin!(deadline);
    let mut transcript = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(TurnError::Cancelled),
        () = &mut deadline => return Err(TurnError::Deadline),
        result = session.load() => result.map_err(adapter("load session"))?,
    };
    if let TurnInput::New(content) = input {
        let message = Message::User { content };
        session
            .append(std::slice::from_ref(&message))
            .await
            .map_err(adapter("save user input"))?;
        transcript.push(message);
    } else if !matches!(transcript.last(), Some(Message::User { .. })) {
        return Err(TurnError::NoPendingInput);
    }
    let existing_len = transcript.len();
    let mut call_ids = HashSet::new();

    for _ in 0..limits.max_model_calls {
        let step = async {
            let mut output = TextOutput {
                events: &events,
                response: String::new(),
            };
            match model
                .reply(&transcript, &mut output)
                .await
                .map_err(adapter("model"))?
            {
                ModelReply::Text { chunks } => {
                    if output.response.trim().is_empty()
                        && chunks.iter().all(|chunk| chunk.trim().is_empty())
                    {
                        return Err(TurnError::Empty);
                    }
                    for delta in chunks {
                        output.push(delta).await?;
                    }
                    let response = output.response;
                    transcript.push(Message::Assistant {
                        content: response.clone(),
                    });
                    Ok(Some(response))
                }
                ModelReply::ToolCalls { calls } => {
                    if calls.is_empty()
                        || calls
                            .iter()
                            .any(|call| call.id.is_empty() || !call_ids.insert(call.id.clone()))
                    {
                        return Err(TurnError::InvalidCall);
                    }
                    let mut results = Vec::with_capacity(calls.len());
                    for call in &calls {
                        emit(
                            &events,
                            TurnEvent::ToolStarted {
                                id: call.id.clone(),
                                name: call.name.clone(),
                            },
                        )
                        .await?;
                        let content = tools.invoke(call).await.map_err(adapter("tool"))?;
                        emit(
                            &events,
                            TurnEvent::ToolFinished {
                                id: call.id.clone(),
                            },
                        )
                        .await?;
                        results.push(Message::Tool {
                            tool_call_id: call.id.clone(),
                            content,
                        });
                    }
                    transcript.push(Message::AssistantToolCalls { calls });
                    transcript.extend(results);
                    Ok(None)
                }
            }
        };

        let response = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(TurnError::Cancelled),
            () = &mut deadline => return Err(TurnError::Deadline),
            result = step => result?,
        };
        if let Some(response) = response {
            // Once persistence starts, wait for its result even if the caller cancels.
            session
                .append(&transcript[existing_len..])
                .await
                .map_err(adapter("commit turn"))?;
            return Ok(CommittedTurn {
                session_id: session.id().clone(),
                response,
            });
        }
    }

    Err(TurnError::Budget)
}

async fn emit(events: &mpsc::Sender<TurnEvent>, event: TurnEvent) -> Result<(), TurnError> {
    events.send(event).await.map_err(|_| TurnError::Cancelled)
}
