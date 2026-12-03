use std::collections::BTreeMap;
use std::env;
use std::io;
use std::net::IpAddr;

use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use eventsource_stream::{EventStreamError, Eventsource};
use futures_util::{StreamExt, stream};
use hermes_contracts::{Message, ModelReply, ToolCall};
use hermes_runtime::{AdapterError, Model, TextOutput};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::json;

use crate::fixture::FixtureModel;

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

pub enum ChatModel {
    Fixture(FixtureModel),
    Completions(Completions),
}

pub struct Completions {
    client: Client,
    endpoint: Url,
    model: String,
    key: Option<String>,
    stream: bool,
    fixture_tools: bool,
}

impl Completions {
    pub fn new(base_url: &str, model: String, stream: bool, fixture_tools: bool) -> Result<Self> {
        let mut endpoint = Url::parse(base_url).context("invalid model base URL")?;
        let loopback = endpoint.host_str().is_some_and(|host| {
            host == "localhost"
                || host
                    .trim_matches(['[', ']'])
                    .parse::<IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
        ensure!(
            endpoint.host().is_some()
                && (endpoint.scheme() == "https" || (endpoint.scheme() == "http" && loopback))
                && endpoint.username().is_empty()
                && endpoint.password().is_none()
                && endpoint.query().is_none()
                && endpoint.fragment().is_none(),
            "use an HTTPS base URL or loopback HTTP, without embedded credentials, query, or fragment"
        );
        ensure!(!model.trim().is_empty(), "model name is empty");
        endpoint
            .path_segments_mut()
            .map_err(|()| anyhow::anyhow!("invalid model base path"))?
            .pop_if_empty()
            .push("chat")
            .push("completions");
        let builder = Client::builder().redirect(reqwest::redirect::Policy::none());
        let client = if loopback {
            builder.no_proxy()
        } else {
            builder
        }
        .build()?;
        let key = env::var("HERMES_CHAT_COMPLETIONS_API_KEY")
            .ok()
            .filter(|key| !key.is_empty());
        Ok(Self {
            client,
            endpoint,
            model,
            key,
            stream,
            fixture_tools,
        })
    }

    async fn complete(
        &self,
        history: &[Message],
        output: &mut TextOutput<'_>,
    ) -> Result<ModelReply, AdapterError> {
        let messages = history
            .iter()
            .map(|message| {
                Ok(match message {
                    Message::User { content } => json!({"role": "user", "content": content}),
                    Message::Assistant { content } => {
                        json!({"role": "assistant", "content": content})
                    }
                    Message::AssistantToolCalls { calls } if self.fixture_tools => {
                        let calls: Vec<_> = calls.iter().map(|call| json!({
                            "id": call.id, "type": "function",
                            "function": {"name": call.name, "arguments": call.arguments.to_string()}
                        })).collect();
                        json!({"role": "assistant", "content": null, "tool_calls": calls})
                    }
                    Message::Tool {
                        tool_call_id,
                        content,
                        ..
                    } if self.fixture_tools => {
                        json!({"role": "tool", "tool_call_id": tool_call_id, "content": content})
                    }
                    _ => {
                        return Err(io::Error::other(
                            "enable --fixture-tools to replay a tool session",
                        ));
                    }
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut body = json!({"model": self.model, "messages": messages, "stream": self.stream});
        if self.fixture_tools {
            body["tools"] = json!([{
                "type": "function",
                "function": {
                    "name": "fixture_echo", "description": "Return the supplied text unchanged.",
                    "parameters": {
                        "type": "object", "properties": {"text": {"type": "string"}},
                        "required": ["text"], "additionalProperties": false
                    }
                }
            }]);
        }
        let mut request = self.client.post(self.endpoint.clone()).json(&body);
        if let Some(key) = &self.key {
            request = request.bearer_auth(key);
        }
        let mut response = request.send().await.map_err(reqwest::Error::without_url)?;
        if !response.status().is_success() {
            return Err(
                io::Error::other(format!("model HTTP status {}", response.status())).into(),
            );
        }
        if self.stream {
            return read_stream(response, output, self.fixture_tools).await;
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(reqwest::Error::without_url)?
        {
            if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
                return Err(io::Error::other("model response exceeds size limit").into());
            }
            body.extend_from_slice(&chunk);
        }
        let completion: Completion = serde_json::from_slice(&body)
            .map_err(|_| io::Error::other("invalid model response"))?;
        let choice = completion
            .choices
            .into_iter()
            .next()
            .ok_or_else(|| io::Error::other("model response has no choices"))?;
        let message = choice.message;
        let calls = message.tool_calls.unwrap_or_default();
        if message.role != "assistant" || message.function_call.is_some() {
            return Err(io::Error::other("invalid assistant message").into());
        }
        let reason = choice.finish_reason.as_deref();
        if self.fixture_tools
            && reason.is_some_and(|reason| reason.eq_ignore_ascii_case("tool_calls"))
            && !calls.is_empty()
            && message
                .content
                .as_deref()
                .is_none_or(|text| text.trim().is_empty())
        {
            let calls = calls
                .into_iter()
                .map(WireCall::into_call)
                .collect::<Result<_, _>>()?;
            return Ok(ModelReply::ToolCalls { calls });
        }
        if !calls.is_empty() || !reason.is_none_or(|reason| reason.eq_ignore_ascii_case("stop")) {
            return Err(
                io::Error::other("model did not return a completed supported reply").into(),
            );
        }
        let content = message
            .content
            .ok_or_else(|| io::Error::other("model returned no text"))?;
        Ok(ModelReply::Text {
            chunks: vec![content],
        })
    }
}

#[derive(Deserialize)]
struct Completion {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    finish_reason: Option<String>,
    message: Reply,
}

#[derive(Deserialize)]
struct Reply {
    role: String,
    #[serde(default)]
    tool_calls: Option<Vec<WireCall>>,
    function_call: Option<serde_json::Value>,
    content: Option<String>,
}

#[async_trait]
impl Model for ChatModel {
    async fn reply(
        &mut self,
        messages: &[Message],
        output: &mut TextOutput<'_>,
    ) -> Result<ModelReply, AdapterError> {
        match self {
            Self::Fixture(model) => model.reply(messages, output).await,
            Self::Completions(model) => model.complete(messages, output).await,
        }
    }
}

#[derive(Deserialize)]
struct StreamFrame {
    choices: Vec<StreamChoice>,
}

#[derive(Deserialize)]
struct StreamChoice {
    index: usize,
    delta: Delta,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct Delta {
    role: Option<String>,
    content: Option<String>,
    tool_calls: Option<Vec<CallDelta>>,
    function_call: Option<serde_json::Value>,
}

async fn read_stream(
    response: reqwest::Response,
    output: &mut TextOutput<'_>,
    fixture_tools: bool,
) -> Result<ModelReply, AdapterError> {
    let chunks = stream::try_unfold((response, 0), |(mut response, total)| async move {
        let Some(chunk) = response
            .chunk()
            .await
            .map_err(reqwest::Error::without_url)?
        else {
            return Ok::<_, AdapterError>(None);
        };
        if chunk.len() > MAX_RESPONSE_BYTES - total {
            return Err(io::Error::other("model response exceeds size limit").into());
        }
        let size = chunk.len();
        Ok(Some((chunk, (response, total + size))))
    });
    let mut events = Box::pin(chunks.eventsource());
    let mut finish = None;
    let mut calls = BTreeMap::<usize, PartialCall>::new();
    let mut has_text = false;
    while let Some(event) = events.next().await {
        let event = event.map_err(|error| match error {
            EventStreamError::Transport(source) => source,
            _ => io::Error::other("invalid model stream").into(),
        })?;
        if event.event == "error" {
            return Err(io::Error::other("model returned a stream error").into());
        }
        if event.data == "[DONE]" {
            break;
        }
        let frame: StreamFrame = serde_json::from_str(&event.data)
            .map_err(|_| io::Error::other("invalid model stream frame"))?;
        for choice in frame.choices.into_iter().filter(|choice| choice.index == 0) {
            let delta = choice.delta;
            if finish.is_some()
                || delta
                    .role
                    .as_deref()
                    .is_some_and(|role| role != "assistant")
                || delta.function_call.is_some()
            {
                return Err(io::Error::other("model returned an unsupported stream delta").into());
            }
            for update in delta.tool_calls.unwrap_or_default() {
                if !fixture_tools
                    || update
                        .kind
                        .as_deref()
                        .is_some_and(|kind| kind != "function")
                {
                    return Err(io::Error::other("unsupported streamed tool call").into());
                }
                let call = calls.entry(update.index).or_default();
                if let Some(id) = update.id {
                    call.id.push_str(&id);
                }
                if let Some(function) = update.function {
                    if let Some(name) = function.name {
                        call.name.push_str(&name);
                    }
                    if let Some(arguments) = function.arguments {
                        call.arguments.push_str(&arguments);
                    }
                }
            }
            if let Some(content) = delta.content {
                has_text |= !content.trim().is_empty();
                output.push(content).await?;
            }
            finish = choice.finish_reason;
        }
    }
    match finish.as_deref() {
        Some(reason) if reason.eq_ignore_ascii_case("stop") && calls.is_empty() => {
            Ok(ModelReply::Text { chunks: Vec::new() })
        }
        Some(reason)
            if reason.eq_ignore_ascii_case("tool_calls") && !calls.is_empty() && !has_text =>
        {
            let calls = calls
                .into_values()
                .map(|call| parse_call(call.id, call.name, &call.arguments))
                .collect::<Result<_, _>>()?;
            Ok(ModelReply::ToolCalls { calls })
        }
        _ => Err(io::Error::other("model stream ended without a completed supported reply").into()),
    }
}

#[derive(Deserialize)]
struct WireCall {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    function: WireFunction,
}

#[derive(Deserialize)]
struct WireFunction {
    name: String,
    arguments: String,
}

impl WireCall {
    fn into_call(self) -> Result<ToolCall, io::Error> {
        if self.kind != "function" {
            return Err(io::Error::other("unsupported tool call type"));
        }
        parse_call(self.id, self.function.name, &self.function.arguments)
    }
}

#[derive(Deserialize)]
struct CallDelta {
    index: usize,
    id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    function: Option<FunctionDelta>,
}

#[derive(Deserialize)]
struct FunctionDelta {
    name: Option<String>,
    arguments: Option<String>,
}

#[derive(Default)]
struct PartialCall {
    id: String,
    name: String,
    arguments: String,
}

fn parse_call(id: String, name: String, raw: &str) -> Result<ToolCall, io::Error> {
    let arguments: serde_json::Value = serde_json::from_str(raw)
        .map_err(|_| io::Error::other("model returned invalid tool arguments"))?;
    if id.is_empty() || name.is_empty() || !arguments.is_object() {
        return Err(io::Error::other("model returned an incomplete tool call"));
    }
    Ok(ToolCall {
        id,
        name,
        arguments,
    })
}
