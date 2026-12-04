use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use hermes_runtime::AdapterError;
use serde_json::{Value, json};
use similar::TextDiff;
use tokio_util::sync::CancellationToken;

use crate::read_file::MAX_FILE_BYTES;
use crate::redact::{KeyLine, PRIVATE_KEY_MARKER, PrivateKeyBlocks, file_line};
use crate::workspace::{Workspace, WorkspaceRead, WorkspaceWrite};
use crate::write_file;

struct Replacement<'a> {
    path: PathBuf,
    old: &'a str,
    new: &'a str,
    all: bool,
}

impl<'a> Replacement<'a> {
    fn from_arguments(arguments: &'a Value) -> io::Result<Self> {
        let path = write_file::target(arguments)?;
        let old = arguments
            .get("old_string")
            .and_then(Value::as_str)
            .filter(|old| !old.trim().is_empty())
            .ok_or_else(|| io::Error::other("patch requires nonblank old_string"))?;
        let new = arguments
            .get("new_string")
            .and_then(Value::as_str)
            .ok_or_else(|| io::Error::other("patch requires new_string"))?;
        if old == new {
            return Err(io::Error::other("old_string and new_string must differ"));
        }
        write_file::validate_text(old)?;
        write_file::validate_text(new)?;
        let all = arguments
            .get("replace_all")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(Self {
            path,
            old,
            new,
            all,
        })
    }
}

pub fn preflight(arguments: &Value) -> io::Result<()> {
    Replacement::from_arguments(arguments).map(|_| ())
}

pub async fn invoke(workspace: Arc<Workspace>, arguments: &Value) -> Result<String, AdapterError> {
    let arguments = arguments.clone();
    let cancel = CancellationToken::new();
    let _cancel_on_drop = cancel.clone().drop_guard();
    let outcome = tokio::task::spawn_blocking(move || {
        let result = Replacement::from_arguments(&arguments)
            .and_then(|replacement| apply(&workspace, replacement, &cancel));
        match result {
            Ok(result) => result,
            Err(error) => json!({"success": false, "error": error.to_string()}),
        }
    })
    .await?;
    Ok(outcome.to_string())
}

fn apply(
    workspace: &Workspace,
    edit: Replacement<'_>,
    cancel: &CancellationToken,
) -> io::Result<Value> {
    let WorkspaceRead::File(snapshot) = workspace.read(&edit.path, MAX_FILE_BYTES)? else {
        return Err(io::Error::other("patch requires a regular file"));
    };
    let content = std::str::from_utf8(&snapshot.bytes).map_err(io::Error::other)?;
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let matches = content.match_indices(edit.old);
    let count = if edit.all {
        matches.count()
    } else {
        matches.take(2).count()
    };
    if count == 0 {
        return Err(io::Error::other(
            "Could not find a match for old_string in the file",
        ));
    }
    if count > 1 && !edit.all {
        return Err(io::Error::other(
            "old_string matches multiple locations. Include surrounding text to find one location or set replace_all.",
        ));
    }
    let size = (content.len() - count * edit.old.len())
        .saturating_add(count.saturating_mul(edit.new.len()));
    if size as u64 > MAX_FILE_BYTES {
        return Err(io::Error::other(
            "patch would exceed the workspace file size limit",
        ));
    }
    let changed = content.replacen(edit.old, edit.new, count);
    write_file::validate_text(&changed)?;
    write_file::validate_syntax(&edit.path, &changed)?;
    let result = workspace.replace_snapshot(
        &edit.path,
        &snapshot,
        changed.as_bytes(),
        MAX_FILE_BYTES,
        cancel,
    )?;
    let WorkspaceWrite::Written { path, .. } = result else {
        return Err(io::Error::other(
            "The file changed during patch. Read the current file and retry the edit.",
        ));
    };
    Ok(json!({
        "success": true,
        "diff": diff(content, &changed, &path),
        "files_modified": [path],
        "resolved_path": path,
    }))
}

fn diff(before: &str, after: &str, path: &Path) -> String {
    let before = redact(before);
    let after = redact(after);
    let mut diff = TextDiff::configure()
        .timeout(Duration::from_millis(250))
        .diff_lines(&before, &after)
        .unified_diff()
        .header(
            &format!("a/{}", path.display()),
            &format!("b/{}", path.display()),
        )
        .to_string();
    const MAX_DIFF_BYTES: usize = 100_000;
    if diff.len() > MAX_DIFF_BYTES {
        let mut end = MAX_DIFF_BYTES;
        while !diff.is_char_boundary(end) {
            end -= 1;
        }
        diff.truncate(end);
        diff.push_str("\n... [truncated]");
    }
    diff
}

fn redact(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut keys = PrivateKeyBlocks::default();
    for line in text.split_inclusive('\n') {
        let plain = line.strip_suffix('\n').unwrap_or(line);
        match keys.observe(plain) {
            KeyLine::Ordinary => output.push_str(&file_line(plain)),
            KeyLine::Beginning => output.push_str(PRIVATE_KEY_MARKER),
            KeyLine::Covered => continue,
        }
        if plain.len() < line.len() {
            output.push('\n');
        }
    }
    output
}
