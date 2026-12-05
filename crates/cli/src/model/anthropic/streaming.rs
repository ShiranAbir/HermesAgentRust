use std::io;

use futures_util::StreamExt;
use hermes_contracts::{ModelReply, ToolCall};
use hermes_runtime::{AdapterError, TextOutput};
use serde::Deserialize;
use serde_json::{Map, Value};

use super::Block;
use crate::model::{UsageMode, report_normalized_usage, response_events};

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
        usage: Option<Value>,
    },
    MessageStop,
    Error,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Start {
    role: String,
    usage: Option<Value>,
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
    let mut usage = Map::new();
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
                merge_usage(&mut usage, message.usage);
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
            Event::MessageDelta {
                delta,
                usage: delta_usage,
            } if started && pending.is_none() && finish.is_none() => {
                finish = delta.stop_reason;
                merge_usage(&mut usage, delta_usage);
            }
            Event::MessageStop if started && pending.is_none() => {
                let reply = match finish.as_deref() {
                    Some("tool_use") if !calls.is_empty() => ModelReply::ToolCalls {
                        reasoning: Vec::new(),
                        calls,
                        content: None,
                    },
                    Some("end_turn" | "stop_sequence") if calls.is_empty() && text_blocks > 0 => {
                        ModelReply::Text {
                            reasoning: Vec::new(),
                            chunks: Vec::new(),
                        }
                    }
                    _ => {
                        return Err(io::Error::other(
                            "model did not return a completed supported reply",
                        )
                        .into());
                    }
                };
                let usage = (!usage.is_empty()).then_some(Value::Object(usage));
                report_normalized_usage(output, usage.as_ref(), UsageMode::Anthropic).await?;
                return Ok(reply);
            }
            Event::Error => return Err(io::Error::other("model returned a stream error").into()),
            Event::Other => {}
            _ => return Err(io::Error::other("invalid Anthropic stream event order").into()),
        }
    }
    Err(io::Error::other("Anthropic stream ended before message_stop").into())
}

fn merge_usage(target: &mut Map<String, Value>, source: Option<Value>) {
    if let Some(source) = source.and_then(|value| value.as_object().cloned()) {
        target.extend(source);
    }
}
