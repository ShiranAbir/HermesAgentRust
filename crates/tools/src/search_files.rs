mod content;

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cap_fs_ext::DirExt;
use cap_std::fs::{Dir, ReadDir};
use content::ContentQuery;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use hermes_runtime::AdapterError;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::workspace::{SearchRoot, Workspace, permitted_component};

const MAX_PAGE: u64 = 1_000;

pub fn path(arguments: &Value) -> io::Result<PathBuf> {
    let raw = match arguments.get("path") {
        None | Some(Value::Null) => ".",
        Some(Value::String(raw)) if raw.trim().is_empty() => ".",
        Some(Value::String(raw)) => raw,
        _ => return Err(io::Error::other("expected one workspace search path")),
    };
    Workspace::relative_path(raw)
}

pub async fn invoke(workspace: Arc<Workspace>, arguments: &Value) -> Result<String, AdapterError> {
    if arguments
        .get("order")
        .is_some_and(|value| value != "discovery")
    {
        return Ok(json!({"error": "Workspace search supports discovery order."}).to_string());
    }
    let pattern = arguments
        .get("pattern")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let query = match arguments.get("target").and_then(Value::as_str) {
        Some("files" | "find") => filename_glob(pattern)
            .map(Query::Names)
            .map_err(|_| "Invalid filename glob."),
        Some("content" | "grep") | None => {
            ContentQuery::parse(arguments, pattern).map(Query::Content)
        }
        _ => Err("Unsupported search target."),
    };
    let query = match query {
        Ok(query) => query,
        Err(error) => return Ok(json!({"error": error}).to_string()),
    };
    let offset = arguments
        .get("offset")
        .and_then(Value::as_i64)
        .unwrap_or_default()
        .max(0) as u64;
    let limit = (arguments
        .get("limit")
        .and_then(Value::as_i64)
        .unwrap_or(50)
        .max(1) as u64)
        .min(MAX_PAGE);
    let root = path(arguments)?;
    let cancellation = CancellationToken::new();
    let _cancel_on_drop = cancellation.clone().drop_guard();
    let result = tokio::task::spawn_blocking(move || match query {
        Query::Names(matcher) => search(&workspace, &root, &matcher, offset, limit, &cancellation),
        Query::Content(query) => query.search(&workspace, &root, offset, limit, &cancellation),
    })
    .await?;
    Ok(result
        .unwrap_or_else(|error| json!({"total_count": 0, "error": error.to_string()}))
        .to_string())
}

fn filename_glob(pattern: &str) -> Result<GlobSet, globset::Error> {
    let basename = pattern.rsplit('/').next().unwrap_or_default();
    let glob = if basename.starts_with('*') {
        basename.to_owned()
    } else {
        format!("*{basename}")
    };
    let glob = GlobBuilder::new(&glob).backslash_escape(true).build()?;
    GlobSetBuilder::new().add(glob).build()
}

fn search(
    workspace: &Workspace,
    root: &Path,
    matcher: &GlobSet,
    offset: u64,
    limit: u64,
    cancel: &CancellationToken,
) -> io::Result<Value> {
    let last = offset + limit;
    let mut count = 0;
    let mut files = Vec::new();
    walk(workspace, root, cancel, |entry| {
        if entry.explicit || matcher.is_match(entry.name) {
            count += 1;
            if count > last {
                return Ok(false);
            }
            if count > offset {
                files.push(entry.path.to_owned());
            }
        }
        Ok(true)
    })?;
    let mut result = result_page(count, count > last, last);
    if !files.is_empty() {
        result["files"] = json!(files);
    }
    Ok(result)
}

fn result_page(total: u64, truncated: bool, next_offset: u64) -> Value {
    let mut result = json!({"total_count": total});
    if truncated {
        result["truncated"] = json!(true);
        result["total_count_is_lower_bound"] = json!(true);
        result["_hint"] = json!(format!(
            "Results truncated. Use offset={next_offset} to see more, or narrow with a more specific pattern or file_glob."
        ));
    }
    result
}

enum Query {
    Names(GlobSet),
    Content(ContentQuery),
}

struct Entry<'a> {
    parent: &'a Dir,
    name: &'a OsStr,
    path: &'a Path,
    is_directory: bool,
    explicit: bool,
}

fn walk(
    workspace: &Workspace,
    root: &Path,
    cancel: &CancellationToken,
    mut visit: impl FnMut(Entry<'_>) -> io::Result<bool>,
) -> io::Result<()> {
    check_cancelled(cancel)?;
    let display = if root.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        root.to_path_buf()
    };
    match workspace.search_root(root)? {
        SearchRoot::File { parent, name } => {
            visit(Entry {
                parent: &parent,
                name: &name,
                path: &display,
                is_directory: false,
                explicit: true,
            })?;
        }
        SearchRoot::Directory(directory) => {
            let mut frames = vec![Directory::new(directory, display)?];
            while let Some(frame) = frames.last_mut() {
                check_cancelled(cancel)?;
                let Some(entry) = frame.entries.next() else {
                    frames.pop();
                    continue;
                };
                let entry = entry?;
                let name = entry.file_name();
                if !permitted_component(&name) {
                    continue;
                }
                let entry_type = match entry.file_type() {
                    Ok(entry_type) => entry_type,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => return Err(error),
                };
                let is_directory = entry_type.is_dir() && !name.to_string_lossy().starts_with('.');
                if !is_directory && !entry_type.is_file() {
                    continue;
                }
                let path = frame.path.join(&name);
                if !visit(Entry {
                    parent: &frame.handle,
                    name: &name,
                    path: &path,
                    is_directory,
                    explicit: false,
                })? {
                    break;
                }
                if is_directory {
                    match frame.handle.open_dir_nofollow(&name) {
                        Ok(handle) => frames.push(Directory::new(handle, path)?),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) => return Err(error),
                    }
                }
            }
        }
    }
    Ok(())
}

fn check_cancelled(cancel: &CancellationToken) -> io::Result<()> {
    if cancel.is_cancelled() {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "search cancelled",
        ))
    } else {
        Ok(())
    }
}

struct Directory {
    handle: Dir,
    path: PathBuf,
    entries: ReadDir,
}

impl Directory {
    fn new(handle: Dir, path: PathBuf) -> io::Result<Self> {
        let entries = handle.entries()?;
        Ok(Self {
            handle,
            path,
            entries,
        })
    }
}

/// The tool's model-facing schema.
pub fn definition() -> serde_json::Value {
    serde_json::json!({
        "name": "search_files",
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_a_workspace_without_entering_linked_or_protected_directories() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        let outside = root.path().join("outside");
        std::fs::create_dir_all(project.join("nested")).unwrap();
        std::fs::create_dir_all(project.join(".hermes")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        for file in ["a.rs", "nested/b.rs", ".hermes/secret.rs", ".env"] {
            std::fs::write(project.join(file), "").unwrap();
        }
        std::fs::write(outside.join("external.rs"), "").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside, project.join("escape")).unwrap();
        let workspace = Workspace::open(&project, &root.path().join("state")).unwrap();
        let matcher = filename_glob("*.rs").unwrap();
        let cancel = CancellationToken::new();
        let first = search(&workspace, Path::new(""), &matcher, 0, 1, &cancel).unwrap();
        let second = search(&workspace, Path::new(""), &matcher, 1, 1, &cancel).unwrap();
        assert_eq!(first["truncated"], true);
        assert_eq!(first["total_count"], 2);
        assert_eq!(second["total_count"], 2);
        let mut found = [&first["files"][0], &second["files"][0]].map(|path| {
            Path::new(path.as_str().unwrap())
                .components()
                .skip(1)
                .collect::<PathBuf>()
        });
        found.sort();
        assert_eq!(
            found,
            [PathBuf::from("a.rs"), PathBuf::from("nested").join("b.rs")]
        );
        cancel.cancel();
        assert_eq!(
            search(&workspace, Path::new(""), &matcher, 0, 1, &cancel)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
    }
}
