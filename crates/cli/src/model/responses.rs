use std::{env, io};

use anyhow::{Result, ensure};
use hermes_contracts::{Message, ModelReply, ToolCall};
use hermes_runtime::{AdapterError, TextOutput};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{model_endpoint, read_response};

pub struct Responses {
    client: Client,
    endpoint: Url,
    model: String,
    key: Option<String>,
    tools: Vec<Value>,
}

impl Responses {
    pub fn new(base_url: &str, model: String, stream: bool, tools: Vec<Value>) -> Result<Self> {
        let (client, mut endpoint) = model_endpoint(base_url)?;
        ensure!(!model.trim().is_empty(), "model name is empty");
        ensure!(!stream, "codex_responses streaming is not supported yet");
        endpoint
            .path_segments_mut()
            .map_err(|()| anyhow::anyhow!("invalid model base path"))?
            .pop_if_empty()
            .push("responses");
        let key = env::var("HERMES_RESPONSES_API_KEY")
            .ok()
            .filter(|key| !key.is_empty())
            .or_else(|| {
                if official_openai_api_host(base_url) {
                    env::var("OPENAI_API_KEY")
                        .ok()
                        .filter(|key| !key.is_empty())
                } else {
                    None
                }
            });
        let tools = tools.into_iter().filter_map(|tool| {
            let function = &tool["function"];
            let name = function["name"].as_str()?;
            Some(json!({
                "type": "function",
                "name": name,
                "description": function["description"].as_str().unwrap_or(""),
                "strict": function["strict"].as_bool().unwrap_or(false),
                "parameters": function.get("parameters").cloned().unwrap_or_else(|| json!({"type":"object","properties":{}})),
            }))
        }).collect();
        Ok(Self {
            client,
            endpoint,
            model,
            key,
            tools,
        })
    }

    pub async fn complete(
        &self,
        history: &[Message],
        _output: &mut TextOutput<'_>,
    ) -> Result<ModelReply, AdapterError> {
        let tools_enabled = !self.tools.is_empty();
        let input = responses_input(history, tools_enabled)?;
        let mut body = json!({"model": self.model, "input": input, "store": false});
        if tools_enabled {
            body["tools"] = json!(self.tools);
        }
        let mut request = self.client.post(self.endpoint.clone()).json(&body);
        if let Some(key) = &self.key {
            request = request.bearer_auth(key);
        }
        let response = request.send().await.map_err(reqwest::Error::without_url)?;
        if !response.status().is_success() {
            return Err(
                io::Error::other(format!("model HTTP status {}", response.status())).into(),
            );
        }
        let bytes = read_response(response).await?;
        let response: ApiResponse = serde_json::from_slice(&bytes)
            .map_err(|_| io::Error::other("invalid Responses API response"))?;
        if !response
            .status
            .as_deref()
            .is_some_and(|status| status.eq_ignore_ascii_case("completed"))
        {
            return Err(
                io::Error::other("Responses API did not return a completed response").into(),
            );
        }
        let mut text_parts = Vec::new();
        let mut calls = Vec::new();
        for item in response.output {
            match item.kind.as_str() {
                "message" if item.role.as_deref().is_none_or(|r| r == "assistant") => {
                    let parts: Vec<String> = item
                        .content
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|p| match p.kind.as_str() {
                            "output_text" | "refusal" => p.text.or(p.refusal),
                            _ => None,
                        })
                        .collect();
                    let text = parts.join("");
                    if !text.trim().is_empty() {
                        text_parts.push(text.trim().to_owned());
                    }
                }
                "function_call" => {
                    if item
                        .status
                        .as_deref()
                        .is_some_and(|status| !status.eq_ignore_ascii_case("completed"))
                    {
                        return Err(io::Error::other(
                            "Responses API returned an incomplete function call",
                        )
                        .into());
                    }
                    let id = item
                        .call_id
                        .filter(|s| !s.trim().is_empty())
                        .or(item.id)
                        .unwrap_or_default();
                    let name = item.name.unwrap_or_default();
                    let arguments = item.arguments.ok_or_else(|| {
                        io::Error::other("Responses API function call has no arguments")
                    })?;
                    calls.push(parse_tool_call(id, name, &arguments)?);
                }
                _ => {}
            }
        }
        if !calls.is_empty() && tools_enabled {
            return Ok(ModelReply::ToolCalls {
                calls,
                content: nonempty_text(text_parts),
            });
        }
        if !calls.is_empty() {
            return Err(io::Error::other(
                "Responses API did not return a completed supported reply",
            )
            .into());
        }
        let content = nonempty_text(text_parts)
            .or_else(|| response.output_text.filter(|s| !s.trim().is_empty()))
            .ok_or_else(|| io::Error::other("Responses API returned no text"))?;
        Ok(ModelReply::Text {
            chunks: vec![content],
        })
    }
}

fn official_openai_api_host(base_url: &str) -> bool {
    let Ok(url) = Url::parse(base_url) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    url.scheme() == "https" && (host == "api.openai.com" || host.ends_with(".api.openai.com"))
}

fn nonempty_text(parts: Vec<String>) -> Option<String> {
    let text = parts.join("\n").trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn responses_input(history: &[Message], tools_enabled: bool) -> io::Result<Vec<Value>> {
    let mut input = Vec::new();
    for message in history {
        match message {
            Message::User { content } => {
                input.push(json!({"type":"message","role":"user","content":content}))
            }
            Message::Assistant { content } => {
                input.push(json!({"type":"message","role":"assistant","content":content}))
            }
            Message::AssistantToolCalls { calls, content } if tools_enabled => {
                if let Some(content) = content.as_ref().filter(|s| !s.trim().is_empty()) {
                    input.push(json!({"type":"message","role":"assistant","content":content}));
                }
                for call in calls {
                    input.push(json!({"type":"function_call","call_id":call.id,"name":call.name,"arguments":call.arguments.to_string()}));
                }
            }
            Message::Tool {
                tool_call_id,
                content,
                ..
            } if tools_enabled => {
                input.push(
                    json!({"type":"function_call_output","call_id":tool_call_id,"output":content}),
                );
            }
            _ => {
                return Err(io::Error::other(
                    "enable a toolset to replay a tool session",
                ));
            }
        }
    }
    Ok(input)
}

fn parse_tool_call(id: String, name: String, arguments: &str) -> io::Result<ToolCall> {
    let arguments: Value = serde_json::from_str(arguments)
        .map_err(|_| io::Error::other("invalid function call arguments"))?;
    if id.trim().is_empty() || name.trim().is_empty() || !arguments.is_object() {
        return Err(io::Error::other(
            "model returned an incomplete function call",
        ));
    }
    Ok(ToolCall {
        id,
        name,
        arguments,
    })
}

#[derive(Deserialize)]
struct ApiResponse {
    status: Option<String>,
    #[serde(default)]
    output: Vec<OutputItem>,
    output_text: Option<String>,
}
#[derive(Deserialize)]
struct OutputItem {
    #[serde(rename = "type", default)]
    kind: String,
    role: Option<String>,
    status: Option<String>,
    id: Option<String>,
    call_id: Option<String>,
    name: Option<String>,
    arguments: Option<String>,
    content: Option<Vec<OutputPart>>,
}
#[derive(Deserialize)]
struct OutputPart {
    #[serde(rename = "type", default)]
    kind: String,
    text: Option<String>,
    refusal: Option<String>,
}

#[cfg(test)]
mod auth_tests {
    use super::official_openai_api_host;

    #[test]
    fn ambient_openai_key_host_match_is_exact_and_https_only() {
        assert!(official_openai_api_host("https://api.openai.com/v1"));
        assert!(official_openai_api_host("https://tenant.api.openai.com/v1"));
        assert!(official_openai_api_host("https://api.openai.com./v1"));
        assert!(!official_openai_api_host("http://api.openai.com/v1"));
        assert!(!official_openai_api_host(
            "https://api.openai.com.attacker.test/v1"
        ));
        assert!(!official_openai_api_host(
            "https://proxy.test/api.openai.com/v1"
        ));
    }
}
