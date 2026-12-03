use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufReader};
use std::path::Path;

use anyhow::{Context, Result};
use async_trait::async_trait;
use hermes_contracts::{Message, ModelReply, ToolCall};
use hermes_runtime::{AdapterError, Model, ToolDispatcher, ToolEffect};
use serde::Deserialize;

#[derive(Deserialize)]
struct Step {
    expected_messages: Option<Vec<Message>>,
    reply: ModelReply,
}

pub struct FixtureModel(VecDeque<Step>);

impl FixtureModel {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).context("open model fixture")?;
        serde_json::from_reader(BufReader::new(file))
            .map(Self)
            .context("parse model fixture")
    }
}

#[async_trait]
impl Model for FixtureModel {
    async fn reply(
        &mut self,
        messages: &[Message],
        _output: &mut hermes_runtime::TextOutput<'_>,
    ) -> Result<ModelReply, AdapterError> {
        let step = self.0.pop_front().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "model fixture ran out of replies",
            )
        })?;
        if let Some(expected) = step.expected_messages
            && expected != messages
        {
            return Err(io::Error::other("transcript differs from model fixture").into());
        }
        Ok(step.reply)
    }
}

pub struct FixtureTools(pub bool);

#[async_trait]
impl ToolDispatcher for FixtureTools {
    fn validate(&self, call: &ToolCall) -> Result<ToolEffect, AdapterError> {
        self.echo_text(call).map(|_| ToolEffect::ReplaySafe)
    }

    async fn invoke(&self, call: &ToolCall) -> Result<String, AdapterError> {
        self.echo_text(call).map(str::to_owned)
    }
}

impl FixtureTools {
    fn echo_text<'a>(&self, call: &'a ToolCall) -> Result<&'a str, AdapterError> {
        if !self.0 {
            return Err(io::Error::other("enable --fixture-tools to retry a tool batch").into());
        }
        if call.name != "fixture_echo" {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "unknown fixture tool").into());
        }
        let text = call
            .arguments
            .get("text")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "fixture_echo requires a text string",
                )
            })?;
        Ok(text)
    }
}
