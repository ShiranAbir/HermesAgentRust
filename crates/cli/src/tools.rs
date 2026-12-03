use std::io;

use async_trait::async_trait;
use clap::ValueEnum;
use hermes_contracts::{Message, ToolCall};
use hermes_runtime::{AdapterError, ToolDispatcher, ToolEffect, ToolPreparation};
use serde_json::{Value, json};

use crate::todo;

#[derive(Clone, Copy, PartialEq, ValueEnum)]
pub enum Toolset {
    Todo,
}

#[derive(Clone, Copy)]
enum Tool {
    FixtureEcho,
    TodoList,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Self::FixtureEcho => "fixture_echo",
            Self::TodoList => "todo_list",
        }
    }

    fn definition(self) -> Result<Value, serde_json::Error> {
        let function = match self {
            Self::FixtureEcho => json!({
                "name": self.name(),
                "description": "Return the supplied text unchanged.",
                "parameters": {
                    "type": "object",
                    "properties": {"text": {"type": "string"}},
                    "required": ["text"],
                    "additionalProperties": false
                }
            }),
            Self::TodoList => serde_json::from_str(include_str!("todo_schema.json"))?,
        };
        Ok(json!({"type": "function", "function": function}))
    }
}

pub struct Tools(Vec<Tool>);

impl Tools {
    pub fn new(fixture_echo: bool, toolsets: &[Toolset]) -> Self {
        let mut tools = Vec::new();
        if fixture_echo {
            tools.push(Tool::FixtureEcho);
        }
        if toolsets.contains(&Toolset::Todo) {
            tools.push(Tool::TodoList);
        }
        Self(tools)
    }

    pub fn definitions(&self) -> Result<Vec<Value>, serde_json::Error> {
        self.0.iter().map(|tool| tool.definition()).collect()
    }

    fn selected(&self, name: &str) -> Option<Tool> {
        self.0
            .iter()
            .copied()
            .find(|tool| tool.name() == name || matches!(tool, Tool::TodoList) && name == "todo")
    }
}

#[async_trait]
impl ToolDispatcher for Tools {
    fn prepare(&self, call: &ToolCall) -> Result<ToolPreparation, AdapterError> {
        let Some(tool) = self.selected(&call.name) else {
            return Ok(ToolPreparation::Blocked(format!(
                "'{}' is not available in this execution context. Don't retry it — state the assumption and proceed with the work.",
                call.name
            )));
        };
        if matches!(tool, Tool::FixtureEcho) {
            echo_text(call)?;
        }
        Ok(ToolPreparation::Ready(ToolEffect::ReplaySafe))
    }

    async fn invoke(&self, call: &ToolCall, history: &[Message]) -> Result<String, AdapterError> {
        match self.selected(&call.name) {
            Some(Tool::FixtureEcho) => echo_text(call).map(str::to_owned),
            Some(Tool::TodoList) => Ok(todo::invoke(&call.arguments, history)),
            None => Err(io::Error::other("cannot dispatch an unavailable tool").into()),
        }
    }
}

fn echo_text(call: &ToolCall) -> Result<&str, AdapterError> {
    call.arguments
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "fixture_echo requires a text string",
            )
            .into()
        })
}
