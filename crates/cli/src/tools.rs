use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use clap::ValueEnum;
use hermes_contracts::{Message, SessionId, ToolCall};
use hermes_runtime::{AdapterError, ApprovalDecision, ToolDispatcher, ToolEffect, ToolPreparation};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::terminal::{self, Terminal};
use crate::write_file::ApprovalContext;
use crate::{patch, read_file, search_files, todo, workspace::Workspace, write_file};

#[derive(Clone, Copy, PartialEq, ValueEnum)]
pub enum Toolset {
    Todo,
    File,
    Terminal,
}

enum Tool {
    FixtureEcho,
    TodoList,
    ReadFile(Arc<Workspace>),
    SearchFiles(Arc<Workspace>),
    WriteFile {
        workspace: Arc<Workspace>,
        profile: PathBuf,
    },
    Patch {
        workspace: Arc<Workspace>,
        profile: PathBuf,
    },
    Terminal(Terminal),
}

impl Tool {
    fn name(&self) -> &'static str {
        match self {
            Self::FixtureEcho => "fixture_echo",
            Self::TodoList => "todo_list",
            Self::ReadFile(_) => "read_file",
            Self::SearchFiles(_) => "search_files",
            Self::WriteFile { .. } => "write_file",
            Self::Patch { .. } => "patch",
            Self::Terminal(_) => "terminal",
        }
    }

    fn definition(&self) -> Result<Value, serde_json::Error> {
        let function = match self {
            Self::Terminal(_) => terminal::definition(),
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
            Self::ReadFile(_) => json!({
                "name": self.name(),
                "description": "Read a UTF-8 text file inside the workspace with line numbers and pagination, or list a directory. File output format: 'LINE_NUM|CONTENT'.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "File or directory path relative to the workspace"},
                        "offset": {"type": "integer", "description": "Line to start at (1-indexed); negative reads from the last N lines", "default": 1},
                        "limit": {"type": "integer", "description": "Maximum number of lines to read", "default": 2000, "maximum": 2000}
                    },
                    "required": ["path"]
                }
            }),
            Self::SearchFiles(_) => json!({
                "name": self.name(),
                "description": "Find workspace paths by filename glob or search file contents with a line regex.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": {"type": "string", "description": "Filename glob for files mode, or line regex for content mode"},
                        "target": {"type": "string", "enum": ["files", "content"]},
                        "path": {"type": "string", "description": "Workspace-relative search root", "default": "."},
                        "output_mode": {"type": "string", "enum": ["content", "files_only", "count"], "default": "content"},
                        "file_glob": {"type": "string", "description": "Restrict content search by filename glob"},
                        "context": {"type": "integer", "description": "Lines to show before and after each content match", "default": 0, "maximum": 1000},
                        "limit": {"type": "integer", "default": 50, "maximum": 1000},
                        "offset": {"type": "integer", "default": 0}
                    },
                    "required": ["pattern"]
                }
            }),
            Self::WriteFile { .. } => json!({
                "name": self.name(),
                "description": "Create or replace a UTF-8 text file inside the workspace, including missing parent directories. Replacing an existing file requires a current, complete read or prior write in this task. Workspace writes require approval.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "File path relative to the workspace"},
                        "content": {"type": "string", "description": "Complete text to write"}
                    },
                    "required": ["path", "content"]
                }
            }),
            Self::Patch { .. } => json!({
                "name": self.name(),
                "description": "Replace text in an existing UTF-8 workspace file, matching exact text first, then line-trimmed, collapsed spaces/tabs, escaped control sequences, or hard-wrapped ASCII whitespace. Returns a unified diff. Use replace_all to edit every matching location. For multi-file or bulk edits, send only `patch` instead: a V4A patch that can update, add, delete and move files, validated in full before any file changes. Requires approval.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "File path relative to the workspace"},
                        "old_string": {"type": "string", "description": "Exact existing text to replace"},
                        "new_string": {"type": "string", "description": "Replacement text. An empty string deletes the match."},
                        "replace_all": {"type": "boolean", "default": false},
                        "patch": {"type": "string", "description": "V4A patch, sent instead of path, old_string and new_string. Format:\n*** Begin Patch\n*** Update File: path/to/file\n@@ context hint @@\n context line\n-removed line\n+added line\n*** End Patch"}
                    }
                }
            }),
        };
        Ok(json!({"type": "function", "function": function}))
    }
}

pub struct Tools {
    tools: Vec<Tool>,
    context: ApprovalContext,
}

/// What a trusted prompt shows for one external call, and its grant identity.
pub struct ExternalRequest {
    pub tool: String,
    pub description: String,
    pub rule: String,
}

impl Tools {
    pub fn new(
        fixture_echo: bool,
        toolsets: &[Toolset],
        workspace: Option<Workspace>,
        profile: &Path,
    ) -> Self {
        let mut tools = Vec::new();
        if fixture_echo {
            tools.push(Tool::FixtureEcho);
        }
        if toolsets.contains(&Toolset::Todo) {
            tools.push(Tool::TodoList);
        }
        if let Some(workspace) = workspace {
            let workspace = Arc::new(workspace);
            if toolsets.contains(&Toolset::File) {
                tools.push(Tool::ReadFile(Arc::clone(&workspace)));
                tools.push(Tool::SearchFiles(Arc::clone(&workspace)));
                tools.push(Tool::WriteFile {
                    workspace: Arc::clone(&workspace),
                    profile: profile.to_owned(),
                });
                tools.push(Tool::Patch {
                    workspace: Arc::clone(&workspace),
                    profile: profile.to_owned(),
                });
            }
            if toolsets.contains(&Toolset::Terminal) {
                tools.push(Tool::Terminal(Terminal::new(
                    workspace.root_path().to_owned(),
                    profile.to_owned(),
                )));
            }
        }
        Self {
            tools,
            context: ApprovalContext::SingleQuery,
        }
    }

    /// Resolve unanswerable approvals from `approvals.unattended_mode`, as upstream
    /// does on the API server, instead of `approvals.single_query_mode`.
    pub fn on_unattended_platform(mut self) -> Self {
        self.context = ApprovalContext::UnattendedPlatform;
        self
    }

    /// Resolve unanswerable approvals from `approvals.cron_mode`, as upstream
    /// does for a cron job, instead of `approvals.single_query_mode`.
    pub fn in_cron(mut self) -> Self {
        self.context = ApprovalContext::Cron;
        self
    }

    /// The profile whose approval settings govern a workspace write.
    pub fn profile_for_approval(&self, call: &ToolCall) -> Option<PathBuf> {
        match self.selected(&call.name) {
            Some(Tool::WriteFile { profile, .. } | Tool::Patch { profile, .. }) => {
                Some(profile.clone())
            }
            Some(Tool::Terminal(terminal)) => Some(terminal.profile.clone()),
            _ => None,
        }
    }

    /// Describe an approval-gated workspace write for a prompt. Content never
    /// appears: only the path, or the digest of a multi-file patch.
    pub fn external_request(&self, call: &ToolCall) -> Option<ExternalRequest> {
        let tool = self.selected(&call.name)?;
        let path = call
            .arguments
            .get("path")
            .and_then(Value::as_str)
            .filter(|path| !path.is_empty());
        let (name, description, rule) = match (tool, path) {
            (Tool::WriteFile { .. }, Some(path)) => (
                "write_file",
                format!("Write workspace file {path}"),
                format!("path:{path}"),
            ),
            (Tool::Patch { .. }, Some(path)) => (
                "patch",
                format!("Edit workspace file {path}"),
                format!("path:{path}"),
            ),
            (Tool::Patch { .. }, None) => {
                let patch = call.arguments.get("patch").and_then(Value::as_str)?;
                let digest = Sha256::digest(patch.as_bytes());
                (
                    "patch",
                    format!("Apply a {}-byte multi-file patch", patch.len()),
                    format!(
                        "sha256:{}",
                        digest
                            .iter()
                            .map(|byte| format!("{byte:02x}"))
                            .collect::<String>()
                    ),
                )
            }
            _ => return None,
        };
        Some(ExternalRequest {
            tool: name.to_owned(),
            description,
            rule,
        })
    }

    /// Whether the call is a `terminal` call, which resolves its own approval.
    pub fn is_terminal(&self, call: &ToolCall) -> bool {
        matches!(self.selected(&call.name), Some(Tool::Terminal(_)))
    }

    /// Run the terminal guard, prompting through `prompt` when the surface can ask.
    pub async fn approve_terminal(
        &self,
        session: &SessionId,
        call: &ToolCall,
        prompt: Option<(
            &hermes_runtime::approval::SessionApprovals<'_>,
            &dyn hermes_runtime::approval::ApprovalPrompt,
        )>,
    ) -> ApprovalDecision {
        match self.selected(&call.name) {
            Some(Tool::Terminal(terminal)) => {
                terminal.approve(session, call, self.context, prompt).await
            }
            _ => ApprovalDecision::Unavailable,
        }
    }

    pub fn definitions(&self) -> Result<Vec<Value>, serde_json::Error> {
        self.tools.iter().map(|tool| tool.definition()).collect()
    }

    fn selected(&self, name: &str) -> Option<&Tool> {
        self.tools
            .iter()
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
        let path_result = match tool {
            Tool::FixtureEcho => {
                echo_text(call)?;
                Ok(())
            }
            Tool::ReadFile(_) => read_file::path(&call.arguments).map(|_| ()),
            Tool::SearchFiles(_) => search_files::path(&call.arguments).map(|_| ()),
            Tool::WriteFile { .. } => {
                return Ok(match write_file::preflight(&call.arguments) {
                    Ok(_) => ToolPreparation::Ready(ToolEffect::External),
                    Err(error) => ToolPreparation::Blocked(error.to_string()),
                });
            }
            Tool::Patch { .. } => {
                return Ok(match patch::preflight(&call.arguments) {
                    Ok(_) => ToolPreparation::Ready(ToolEffect::External),
                    Err(error) => ToolPreparation::Blocked(error.to_string()),
                });
            }
            Tool::Terminal(terminal) => {
                // A rejected call returns its envelope from `invoke` without any effect.
                return Ok(match terminal::request(&call.arguments, &terminal.cwd) {
                    Ok(_) => ToolPreparation::Ready(ToolEffect::External),
                    Err(_) => ToolPreparation::Ready(ToolEffect::ReplaySafe),
                });
            }
            Tool::TodoList => Ok(()),
        };
        if let Err(error) = path_result {
            return Ok(ToolPreparation::Blocked(error.to_string()));
        }
        Ok(ToolPreparation::Ready(ToolEffect::ReplaySafe))
    }

    async fn approve_external(&self, session: &SessionId, call: &ToolCall) -> ApprovalDecision {
        match self.selected(&call.name) {
            Some(Tool::Terminal(_)) => self.approve_terminal(session, call, None).await,
            Some(Tool::WriteFile { profile, .. } | Tool::Patch { profile, .. }) => {
                write_file::approval(profile.clone(), self.context).await
            }
            _ => ApprovalDecision::Unavailable,
        }
    }

    async fn invoke(&self, call: &ToolCall, history: &[Message]) -> Result<String, AdapterError> {
        if !matches!(call.name.as_str(), "read_file" | "search_files")
            && let Some(Tool::ReadFile(workspace)) = self.selected("read_file")
        {
            workspace.reset_read_hits();
        }
        match self.selected(&call.name) {
            Some(Tool::FixtureEcho) => echo_text(call).map(str::to_owned),
            Some(Tool::TodoList) => Ok(todo::invoke(&call.arguments, history)),
            Some(Tool::ReadFile(workspace)) => {
                read_file::invoke(Arc::clone(workspace), &call.arguments).await
            }
            Some(Tool::SearchFiles(workspace)) => {
                search_files::invoke(Arc::clone(workspace), &call.arguments).await
            }
            Some(Tool::WriteFile { workspace, .. }) => {
                write_file::invoke(Arc::clone(workspace), &call.arguments).await
            }
            Some(Tool::Patch { workspace, .. }) => {
                patch::invoke(Arc::clone(workspace), &call.arguments).await
            }
            Some(Tool::Terminal(terminal)) => Ok(terminal.invoke(call).await),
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
