use std::io;

use async_trait::async_trait;
use clap::ValueEnum;
use hermes_contracts::{Message, ToolCall};
use hermes_runtime::{AdapterError, ToolDispatcher, ToolEffect};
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

    fn selected(&self, name: &str) -> Result<Tool, AdapterError> {
        self.0
            .iter()
            .copied()
            .find(|tool| tool.name() == name || matches!(tool, Tool::TodoList) && name == "todo")
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("tool {name:?} is unavailable in the selected toolsets"),
                )
                .into()
            })
    }
}

#[async_trait]
impl ToolDispatcher for Tools {
    fn validate(&self, call: &ToolCall) -> Result<ToolEffect, AdapterError> {
        match self.selected(&call.name)? {
            Tool::FixtureEcho => {
                echo_text(call)?;
            }
            Tool::TodoList => {}
        }
        Ok(ToolEffect::ReplaySafe)
    }

    async fn invoke(&self, call: &ToolCall, history: &[Message]) -> Result<String, AdapterError> {
        match self.selected(&call.name)? {
            Tool::FixtureEcho => echo_text(call).map(str::to_owned),
            Tool::TodoList => Ok(todo::invoke(&call.arguments, history)),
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
