use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hermes_config::approval::{ApprovalMode, ApprovalPolicy, UnattendedMode};
use hermes_runtime::{AdapterError, ApprovalDecision};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::profiles;
use crate::read_file::MAX_FILE_BYTES;
use crate::workspace::Workspace;

pub fn validate(arguments: &Value) -> io::Result<(PathBuf, &str)> {
    let raw = arguments
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let path = Workspace::relative_path(raw)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| io::Error::other("expected a workspace file path"))?;
    let name = name.to_lowercase().replace('ſ', "s");
    if matches!(
        name.as_str(),
        "agents.md"
            | "claude.md"
            | "soul.md"
            | ".cursorrules"
            | ".bashrc"
            | ".bash_profile"
            | ".profile"
            | ".zshenv"
            | ".zprofile"
            | ".zshrc"
            | ".zlogin"
            | ".netrc"
            | "_netrc"
            | ".npmrc"
            | ".pypirc"
            | ".pgpass"
            | ".git-credentials"
    ) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "workspace writes to this filename require additional authorization",
        ));
    }
    if Path::new(raw)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "docx"
                    | "xlsx"
                    | "pptx"
                    | "pdf"
                    | "odt"
                    | "ods"
                    | "epub"
                    | "db"
                    | "sqlite"
                    | "sqlite3"
            )
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "workspace writes support UTF-8 text files",
        ));
    }
    let content = arguments
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| io::Error::other("write_file requires text content"))?;
    if content.len() as u64 > MAX_FILE_BYTES || content.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "write_file requires UTF-8 text within the file size limit",
        ));
    }
    Ok((path, content))
}

pub async fn approval(profile: PathBuf) -> ApprovalDecision {
    let policy = tokio::task::spawn_blocking(move || {
        profiles::read_config(&profile)
            .ok()
            .and_then(|source| ApprovalPolicy::parse(&source).ok())
    })
    .await;
    match policy {
        Ok(Some(policy))
            if policy.mode == ApprovalMode::Off
                || policy.single_query_mode == UnattendedMode::Approve =>
        {
            ApprovalDecision::Approved
        }
        _ => ApprovalDecision::Unavailable,
    }
}

pub async fn invoke(workspace: Arc<Workspace>, arguments: &Value) -> Result<String, AdapterError> {
    let (path, content) = validate(arguments)?;
    let content = content.to_owned();
    let cancel = CancellationToken::new();
    let _cancel_on_drop = cancel.clone().drop_guard();
    let result = tokio::task::spawn_blocking(move || {
        match workspace.create_file(&path, content.as_bytes(), &cancel) {
            Ok(resolved) => json!({
                "bytes_written": content.len(),
                "dirs_created": false,
                "verified": true,
                "resolved_path": resolved,
                "files_modified": [resolved],
            }),
            Err(error) => json!({"error": error.to_string()}),
        }
    })
    .await?;
    Ok(result.to_string())
}
