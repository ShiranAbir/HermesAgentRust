use std::env;
use std::io;

use anyhow::{Context, Result, ensure};
use hermes_contracts::{Message, ModelReply, ToolCall};
use hermes_runtime::{AdapterError, TextOutput};
use reqwest::header::HeaderValue;
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{UsageMode, model_endpoint, read_response, report_normalized_usage};

mod streaming;

pub struct Messages {
    client: Client,
    endpoint: Url,
    model: String,
    key: Option<HeaderValue>,
    tools: Vec<Value>,
    stream: bool,
    system_prompt: Option<String>,
}

impl Messages {
    pub(super) fn billing_route(&self) -> hermes_runtime::pricing::BillingRoute {
        hermes_runtime::pricing::BillingRoute {
            provider: String::new(),
            model: self.model.clone(),
            base_url: self.endpoint.as_str().to_owned(),
        }
    }

    pub fn with_system_prompt(
        base_url: &str,
        model: String,
        stream: bool,
        tools: Vec<Value>,
        system_prompt: Option<String>,
    ) -> Result<Self> {
        let (client, mut endpoint) = model_endpoint(base_url)?;
        ensure!(!model.trim().is_empty(), "model name is empty");
        let includes_version = endpoint.path().trim_end_matches('/').ends_with("/v1");
        let mut path = endpoint
            .path_segments_mut()
            .map_err(|()| anyhow::anyhow!("invalid model base path"))?;
        path.pop_if_empty();
        if !includes_version {
            path.push("v1");
        }
        path.push("messages");
        drop(path);
        // The standard Anthropic key is an ambient credential. Only send it to the
        // official API origin; custom Anthropic-compatible endpoints must opt in via
        // the Hermes-specific key so an arbitrary base URL cannot receive it.
        let key = env::var("HERMES_ANTHROPIC_MESSAGES_API_KEY")
            .ok()
            .filter(|key| !key.is_empty())
            .or_else(|| {
                is_official_api_endpoint(&endpoint)
                    .then(|| env::var("ANTHROPIC_API_KEY").ok())
                    .flatten()
                    .filter(|key| !key.is_empty())
            })
            .map(|key| {
                let mut header =
                    HeaderValue::from_str(&key).context("invalid Anthropic API key")?;
                header.set_sensitive(true);
                Ok::<_, anyhow::Error>(header)
            })
            .transpose()?;
        let tools = tools
            .into_iter()
            .map(|tool| {
                let function = &tool["function"];
                json!({
                    "name": function["name"],
                    "description": function["description"],
                    "input_schema": function["parameters"],
                })
            })
            .collect();
        Ok(Self {
            client,
            endpoint,
            model,
            key,
            tools,
            stream,
            system_prompt,
        })
    }

    /// The summary request body (`build_anthropic_kwargs` for `[system, ...]`).
    pub fn summary_body(&self, wire: &[Value]) -> io::Result<Value> {
        let (system, history) = super::summary_history(&tool_history_as_text(wire))?;
        let mut body = json!({
            "model": self.model,
            "messages": messages(&history, true)?,
            "max_tokens": output_limit(&self.model),
        });
        if let Some(system) = system.filter(|system| !system.is_empty()) {
            body["system"] = json!(system);
        }
        Ok(body)
    }

    /// One non-streaming, tool-less summary call: upstream's `build_anthropic_kwargs` for
    /// `[system, ...]` with `max_tokens=None` (the model's output limit) and no tools.
    pub async fn summarize(&self, wire: &[Value]) -> Result<String, AdapterError> {
        let body = self.summary_body(wire)?;
        let mut request = self
            .client
            .post(self.endpoint.clone())
            .header("anthropic-version", "2023-06-01")
            .json(&body);
        if let Some(key) = &self.key {
            request = request.header("x-api-key", key);
        }
        let response = request.send().await.map_err(reqwest::Error::without_url)?;
        if !response.status().is_success() {
            return Err(
                io::Error::other(format!("model HTTP status {}", response.status())).into(),
            );
        }
        let bytes = read_response(response).await?;
        let reply: SummaryReply = serde_json::from_slice(&bytes)
            .map_err(|_| io::Error::other("invalid model response"))?;
        if reply.stop_reason.as_deref() == Some("max_tokens") {
            return Err(io::Error::other("summary was truncated").into());
        }
        let text: String = reply
            .content
            .into_iter()
            .filter_map(|block| match block {
                Block::Text { text } => Some(text),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        if text.trim().is_empty() {
            return Err(io::Error::other("summary response was empty").into());
        }
        Ok(text)
    }

    pub async fn complete(
        &self,
        history: &[Message],
        output: &mut TextOutput<'_>,
    ) -> Result<ModelReply, AdapterError> {
        let tools_enabled = !self.tools.is_empty();
        let mut body = json!({
            "model": self.model,
            "messages": messages(history, tools_enabled)?,
            "max_tokens": output_limit(&self.model),
        });
        if let Some(prompt) = &self.system_prompt {
            body["system"] = json!(prompt);
        }
        if tools_enabled {
            body["tools"] = json!(self.tools);
            body["tool_choice"] = json!({"type": "auto"});
        }
        if self.stream {
            body["stream"] = json!(true);
        }
        let mut request = self
            .client
            .post(self.endpoint.clone())
            .header("anthropic-version", "2023-06-01")
            .json(&body);
        if let Some(key) = &self.key {
            request = request.header("x-api-key", key);
        }
        let response = request.send().await.map_err(reqwest::Error::without_url)?;
        if !response.status().is_success() {
            return Err(
                io::Error::other(format!("model HTTP status {}", response.status())).into(),
            );
        }
        if self.stream {
            return streaming::complete(response, output, tools_enabled).await;
        }
        let bytes = read_response(response).await?;
        let reply: Reply = serde_json::from_slice(&bytes)
            .map_err(|_| io::Error::other("invalid model response"))?;
        let usage = reply.usage.clone();
        let result = reply.into_reply(tools_enabled)?;
        report_normalized_usage(output, usage.as_ref(), UsageMode::Anthropic).await?;
        Ok(result)
    }
}

/// A request that declares no tools sends its tool history as assistant text, since Messages
/// rejects `tool_use`/`tool_result` blocks without tool definitions (`tool_history_for_request`).
fn tool_history_as_text(wire: &[Value]) -> Vec<Value> {
    wire.iter()
        .map(|message| {
            let text = message["content"].as_str().unwrap_or_default();
            match message["role"].as_str() {
                Some("tool") => {
                    let id = message["tool_call_id"].as_str().unwrap_or_default();
                    json!({"role": "assistant", "content": format!("[Tool result {id}]: {text}")})
                }
                Some("assistant") if message["tool_calls"].as_array().is_some_and(|c| !c.is_empty()) => {
                    let calls: Vec<String> = message["tool_calls"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|call| call.is_object())
                        .map(|call| {
                            let function = &call["function"];
                            let name = function["name"].as_str().filter(|n| !n.is_empty());
                            let arguments = function["arguments"].as_str().unwrap_or_default();
                            format!("  {}({arguments})", name.unwrap_or("tool"))
                        })
                        .collect();
                    let prefix = if text.is_empty() { String::new() } else { format!("{text}\n") };
                    json!({"role": "assistant", "content": format!("{prefix}[Tool calls:\n{}\n]", calls.join("\n"))})
                }
                _ => message.clone(),
            }
        })
        .collect()
}

fn is_official_api_endpoint(endpoint: &Url) -> bool {
    endpoint.scheme() == "https"
        && endpoint.host_str() == Some("api.anthropic.com")
        && endpoint.port_or_known_default() == Some(443)
}

fn messages(history: &[Message], tools_enabled: bool) -> io::Result<Vec<Value>> {
    let mut messages: Vec<Value> = Vec::new();
    for message in history {
        let (role, content) = match message {
            Message::User { content } => ("user", json!(nonblank(content, "(empty message)"))),
            Message::Assistant { content, .. } => (
                "assistant",
                json!([text_block(nonblank(content, "(empty message)"))]),
            ),
            Message::AssistantToolCalls { calls, content, .. } if tools_enabled => {
                let mut blocks = Vec::with_capacity(calls.len() + usize::from(content.is_some()));
                if let Some(content) = content {
                    blocks.push(text_block(content.as_str()));
                }
                blocks.extend(calls.iter().map(|call| json!({
                    "type": "tool_use", "id": call.id, "name": call.name, "input": call.arguments,
                })));
                ("assistant", Value::Array(blocks))
            }
            Message::Tool {
                tool_call_id,
                content,
                ..
            } if tools_enabled => (
                "user",
                json!([{
                    "type": "tool_result",
                    "tool_use_id": tool_call_id,
                    "content": if content.is_empty() { "(no output)" } else { content },
                }]),
            ),
            _ => {
                return Err(io::Error::other(
                    "enable a toolset to replay a tool session",
                ));
            }
        };
        if let Some(previous) = messages.last_mut()
            && previous["role"] == role
        {
            let first = std::mem::take(&mut previous["content"]);
            let mut blocks = content_blocks(first);
            blocks.extend(content_blocks(content));
            previous["content"] = Value::Array(blocks);
        } else {
            messages.push(json!({"role": role, "content": content}));
        }
    }
    Ok(messages)
}

fn nonblank<'a>(value: &'a str, placeholder: &'a str) -> &'a str {
    if value.trim().is_empty() {
        placeholder
    } else {
        value
    }
}

fn content_blocks(content: Value) -> Vec<Value> {
    match content {
        Value::Array(blocks) => blocks,
        text => vec![text_block(text)],
    }
}

fn text_block(text: impl Into<Value>) -> Value {
    json!({"type": "text", "text": text.into()})
}

#[derive(Deserialize)]
struct Reply {
    role: String,
    stop_reason: String,
    content: Vec<Block>,
    #[serde(default)]
    usage: Option<Value>,
}

#[derive(Deserialize)]
struct SummaryReply {
    #[serde(default)]
    stop_reason: Option<String>,
    content: Vec<Block>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    Text {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    #[serde(other)]
    Unsupported,
}

impl Reply {
    fn into_reply(self, tools_enabled: bool) -> io::Result<ModelReply> {
        if self.role != "assistant" {
            return Err(io::Error::other("invalid assistant message"));
        }
        let mut chunks = Vec::new();
        let mut calls = Vec::new();
        for block in self.content {
            match block {
                Block::Text { text } if calls.is_empty() => chunks.push(text),
                Block::Text { text } if text.trim().is_empty() => {}
                Block::ToolUse { id, name, input }
                    if !id.trim().is_empty() && !name.trim().is_empty() && input.is_object() =>
                {
                    calls.push(ToolCall {
                        id,
                        name,
                        arguments: input,
                    });
                }
                _ => {
                    return Err(io::Error::other(
                        "model returned an unsupported content block",
                    ));
                }
            }
        }
        match self.stop_reason.as_str() {
            "tool_use" if tools_enabled && !calls.is_empty() => {
                let content = (!chunks.is_empty()).then(|| chunks.join("\n"));
                Ok(ModelReply::ToolCalls {
                    reasoning: Vec::new(),
                    calls,
                    content,
                })
            }
            "end_turn" | "stop_sequence" if calls.is_empty() && !chunks.is_empty() => {
                Ok(ModelReply::Text {
                    reasoning: Vec::new(),
                    chunks: vec![chunks.join("\n")],
                })
            }
            _ => Err(io::Error::other(
                "model did not return a completed supported reply",
            )),
        }
    }
}

fn output_limit(model: &str) -> u32 {
    const MODEL_LIMITS: &[(&str, u32)] = &[
        ("claude-fable", 128_000),
        ("claude-sonnet-5", 128_000),
        ("claude-opus-4-8", 128_000),
        ("claude-opus-4-7", 128_000),
        ("claude-opus-4-6", 128_000),
        ("claude-sonnet-4-6", 64_000),
        ("claude-opus-4-5", 64_000),
        ("claude-sonnet-4-5", 64_000),
        ("claude-haiku-4-5", 64_000),
        ("claude-opus-4", 32_000),
        ("claude-sonnet-4", 64_000),
        ("claude-3-7-sonnet", 128_000),
        ("claude-3-5-sonnet", 8_192),
        ("claude-3-5-haiku", 8_192),
        ("claude-3-opus", 4_096),
        ("claude-3-sonnet", 4_096),
        ("claude-3-haiku", 4_096),
        ("minimax", 131_072),
        ("qwen3", 65_536),
    ];
    let model = model.to_ascii_lowercase().replace('.', "-");
    MODEL_LIMITS
        .iter()
        .filter(|(name, _)| model.contains(name))
        .max_by_key(|(name, _)| name.len())
        .map_or(128_000, |(_, limit)| *limit)
}

#[cfg(test)]
mod tests {
    use super::is_official_api_endpoint;
    use reqwest::Url;

    #[test]
    fn ambient_anthropic_key_is_scoped_to_the_official_https_origin() {
        for url in [
            "https://api.anthropic.com",
            "https://api.anthropic.com:443/v1",
        ] {
            assert!(is_official_api_endpoint(&Url::parse(url).unwrap()), "{url}");
        }
        for url in [
            "http://api.anthropic.com",
            "https://api.anthropic.com:8443",
            "https://sub.api.anthropic.com",
            "https://api.anthropic.com.attacker.test",
            "https://gateway.test/api.anthropic.com",
        ] {
            assert!(
                !is_official_api_endpoint(&Url::parse(url).unwrap()),
                "{url}"
            );
        }
    }
}
