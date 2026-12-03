use std::env;
use std::io;
use std::net::IpAddr;

use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use eventsource_stream::{EventStreamError, Eventsource};
use futures_util::{StreamExt, stream};
use hermes_contracts::{Message, ModelReply};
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
}

impl Completions {
    pub fn new(base_url: &str, model: String, stream: bool) -> Result<Self> {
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
                let (role, content) = match message {
                    Message::User { content } => ("user", content),
                    Message::Assistant { content } => ("assistant", content),
                    _ => {
                        return Err(io::Error::other(
                            "this provider supports text-only session history",
                        ));
                    }
                };
                Ok(json!({"role": role, "content": content}))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut request = self.client.post(self.endpoint.clone()).json(&json!({
            "model": self.model, "messages": messages, "stream": self.stream
        }));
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
            return read_stream(response, output).await;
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
        let message = completion
            .choices
            .into_iter()
            .next()
            .filter(|choice| {
                choice
                    .finish_reason
                    .as_deref()
                    .is_none_or(|reason| reason.eq_ignore_ascii_case("stop"))
            })
            .filter(|choice| {
                choice.message.role == "assistant"
                    && choice.message.tool_calls.as_ref().is_none_or(Vec::is_empty)
            })
            .and_then(|choice| choice.message.content)
            .ok_or_else(|| io::Error::other("model did not return a completed text reply"))?;
        Ok(ModelReply::Text {
            chunks: vec![message],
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
    tool_calls: Option<Vec<serde_json::Value>>,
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
    tool_calls: Option<Vec<serde_json::Value>>,
    function_call: Option<serde_json::Value>,
}

async fn read_stream(
    response: reqwest::Response,
    output: &mut TextOutput<'_>,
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
    let mut finished = false;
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
            if finished
                || delta
                    .role
                    .as_deref()
                    .is_some_and(|role| role != "assistant")
                || delta.tool_calls.is_some_and(|calls| !calls.is_empty())
                || delta.function_call.is_some()
            {
                return Err(io::Error::other("model returned an unsupported stream delta").into());
            }
            if let Some(reason) = choice.finish_reason {
                if !reason.eq_ignore_ascii_case("stop") {
                    return Err(
                        io::Error::other("model did not complete the streamed reply").into(),
                    );
                }
                finished = true;
            }
            if let Some(content) = delta.content {
                output.push(content).await?;
            }
        }
    }
    if !finished {
        return Err(io::Error::other("model stream ended before a stop frame").into());
    }
    // The runtime already received and accumulated each delta.
    Ok(ModelReply::Text { chunks: Vec::new() })
}
