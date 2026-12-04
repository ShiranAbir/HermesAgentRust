use std::io;

use futures_util::StreamExt;
use hermes_contracts::{ModelReply, ToolCall};
use hermes_runtime::{AdapterError, TextOutput};
use serde::Deserialize;

use super::Block;
use crate::model::response_events;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event {
    MessageStart {
        message: Start,
    },
    ContentBlockStart {
        index: usize,
        content_block: Block,
    },
    ContentBlockDelta {
        index: usize,
        delta: Delta,
    },
    ContentBlockStop {
        index: usize,
    },
    MessageDelta {
        delta: Stop,
    },
    MessageStop,
    Error,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Start {
    role: String,
}

#[derive(Deserialize)]
struct Stop {
    stop_reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Delta {
    #[serde(rename = "text_delta")]
    Text { text: String },
    #[serde(rename = "input_json_delta")]
    InputJson { partial_json: String },
    #[serde(other)]
    Unsupported,
}

enum Pending {
    Text,
    Tool { call: ToolCall, json: String },
}

pub async fn complete(
    response: reqwest::Response,
    output: &mut TextOutput<'_>,
    tools_enabled: bool,
) -> Result<ModelReply, AdapterError> {
    let mut events = Box::pin(response_events(response));
    let mut started = false;
    let mut pending = None;
    let mut next = 0;
    let mut finish = None;
    let mut calls = Vec::new();
    let mut text_blocks = 0;
    while let Some(event) = events.next().await {
        let event = event?;
        if event.event == "error" {
            return Err(io::Error::other("model returned a stream error").into());
        }
        let event: Event = serde_json::from_str(&event.data)
            .map_err(|_| io::Error::other("invalid Anthropic stream frame"))?;
        match event {
            Event::MessageStart { message } if !started && message.role == "assistant" => {
                started = true;
            }
            Event::ContentBlockStart {
                index,
                content_block,
            } if started && pending.is_none() && finish.is_none() && index == next => {
                pending = Some(match content_block {
                    Block::Text { text } if calls.is_empty() => {
                        if text_blocks > 0 {
                            output.push("\n".into()).await?;
                        }
                        text_blocks += 1;
                        output.push(text).await?;
                        Pending::Text
                    }
                    Block::ToolUse { id, name, input }
                        if tools_enabled
                            && !id.trim().is_empty()
                            && !name.trim().is_empty()
                            && input.is_object() =>
                    {
                        Pending::Tool {
                            call: ToolCall {
                                id,
                                name,
                                arguments: input,
                            },
                            json: String::new(),
                        }
                    }
                    _ => {
                        return Err(io::Error::other(
                            "model returned an unsupported content block",
                        )
                        .into());
                    }
                });
            }
            Event::ContentBlockDelta { index, delta } if index == next => {
                match (pending.as_mut(), delta) {
                    (Some(Pending::Text), Delta::Text { text }) => output.push(text).await?,
                    (Some(Pending::Tool { json, .. }), Delta::InputJson { partial_json }) => {
                        json.push_str(&partial_json);
                    }
                    _ => return Err(io::Error::other("invalid Anthropic content delta").into()),
                }
            }
            Event::ContentBlockStop { index } if index == next && pending.is_some() => {
                if let Some(Pending::Tool { mut call, json }) = pending.take() {
                    if !json.is_empty() {
                        if call
                            .arguments
                            .as_object()
                            .is_some_and(|input| !input.is_empty())
                        {
                            return Err(
                                io::Error::other("model sent conflicting tool inputs").into()
                            );
                        }
                        call.arguments = serde_json::from_str(&json)
                            .map_err(|_| io::Error::other("invalid streamed tool input"))?;
                        if !call.arguments.is_object() {
                            return Err(io::Error::other("invalid streamed tool input").into());
                        }
                    }
                    calls.push(call);
                }
                next += 1;
            }
            Event::MessageDelta { delta } if started && pending.is_none() && finish.is_none() => {
                finish = delta.stop_reason;
            }
            Event::MessageStop if started && pending.is_none() => {
                return match finish.as_deref() {
                    Some("tool_use") if !calls.is_empty() => Ok(ModelReply::ToolCalls {
                        calls,
                        content: None,
                    }),
                    Some("end_turn" | "stop_sequence") if calls.is_empty() && text_blocks > 0 => {
                        Ok(ModelReply::Text { chunks: Vec::new() })
                    }
                    _ => Err(
                        io::Error::other("model did not return a completed supported reply").into(),
                    ),
                };
            }
            Event::Error => return Err(io::Error::other("model returned a stream error").into()),
            Event::Other => {}
            _ => return Err(io::Error::other("invalid Anthropic stream event order").into()),
        }
    }
    Err(io::Error::other("Anthropic stream ended before message_stop").into())
}
