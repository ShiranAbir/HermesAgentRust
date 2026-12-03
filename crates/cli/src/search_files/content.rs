use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use regex::{Regex, RegexBuilder};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{Entry, check_cancelled, result_page, walk};
use crate::read_file::MAX_FILE_BYTES;
use crate::workspace::{Workspace, read_regular};

#[derive(Clone, Copy)]
enum ContentMode {
    FilesOnly,
    Count,
}

pub(super) struct ContentQuery {
    regex: Regex,
    file_glob: Option<GlobSet>,
    mode: ContentMode,
}

impl ContentQuery {
    pub(super) fn parse(arguments: &Value, pattern: &str) -> Result<Self, &'static str> {
        if pattern.is_empty() {
            return Err("Content search requires a nonempty pattern.");
        }
        let mut escaped = false;
        for character in pattern.chars() {
            if character == '\n' || escaped && character == 'n' {
                return Err("Workspace content search supports single-line patterns.");
            }
            escaped = !escaped && character == '\\';
        }
        let mode = match arguments.get("output_mode").and_then(Value::as_str) {
            Some("files_only") => ContentMode::FilesOnly,
            Some("count") => ContentMode::Count,
            _ => {
                return Err(
                    "Workspace content search supports output_mode='files_only' or 'count'.",
                );
            }
        };
        if arguments
            .get("context")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            > 0
        {
            return Err("Context rows require content output.");
        }
        let regex = RegexBuilder::new(pattern)
            .size_limit(10 * 1024 * 1024)
            .build()
            .map_err(|_| "Invalid content regex.")?;
        let file_glob = arguments
            .get("file_glob")
            .and_then(Value::as_str)
            .filter(|glob| !glob.is_empty())
            .map(|glob| {
                let glob = GlobBuilder::new(glob)
                    .backslash_escape(true)
                    .literal_separator(true)
                    .build()?;
                GlobSetBuilder::new().add(glob).build()
            })
            .transpose()
            .map_err(|_| "Invalid content file glob.")?;
        Ok(Self {
            regex,
            file_glob,
            mode,
        })
    }

    pub(super) fn search(
        &self,
        workspace: &Workspace,
        root: &Path,
        offset: u64,
        limit: u64,
        cancel: &CancellationToken,
    ) -> io::Result<Value> {
        let last = offset + limit;
        let mut matched_files = 0;
        let mut matched_lines = 0;
        let mut files = Vec::new();
        let mut counts = BTreeMap::new();
        let mut skipped_files = false;
        walk(workspace, root, cancel, |entry| {
            if entry.is_directory || !self.accepts(&entry) {
                return Ok(true);
            }
            let bytes = match read_regular(entry.parent, entry.name, MAX_FILE_BYTES) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::PermissionDenied | io::ErrorKind::FileTooLarge
                    ) =>
                {
                    skipped_files = true;
                    return Ok(true);
                }
                Err(error) => return Err(error),
            };
            let Ok(text) = std::str::from_utf8(&bytes) else {
                return Ok(true);
            };
            if bytes.contains(&0) {
                return Ok(true);
            }
            let mut count = 0;
            for line in text.lines() {
                check_cancelled(cancel)?;
                if self.regex.is_match(line) {
                    count += 1;
                    if matches!(self.mode, ContentMode::FilesOnly) {
                        break;
                    }
                }
            }
            if count == 0 {
                return Ok(true);
            }
            matched_files += 1;
            if matched_files > last {
                return Ok(false);
            }
            matched_lines += count;
            if matched_files > offset {
                match self.mode {
                    ContentMode::FilesOnly => files.push(entry.path.to_owned()),
                    ContentMode::Count => {
                        counts.insert(entry.path.to_owned(), count);
                    }
                }
            }
            Ok(true)
        })?;
        let total = match self.mode {
            ContentMode::FilesOnly => matched_files,
            ContentMode::Count => matched_lines,
        };
        let mut result = result_page(total, matched_files > last, last);
        if !files.is_empty() {
            result["files"] = json!(files);
        }
        if !counts.is_empty()
            || matches!(self.mode, ContentMode::Count) && offset == 0 && !skipped_files
        {
            result["counts"] = json!(counts);
        }
        if skipped_files {
            result["warning"] =
                json!("Some files were too large or unavailable in this workspace.");
        }
        Ok(result)
    }

    fn accepts(&self, entry: &Entry<'_>) -> bool {
        if entry.explicit {
            return true;
        }
        if let Some(glob) = &self.file_glob {
            return glob.is_match(entry.name) || glob.is_match(entry.path);
        }
        !entry.name.to_string_lossy().starts_with('.')
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_matching_lines_without_returning_file_contents() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        std::fs::create_dir(&project).unwrap();
        for (name, contents) in [
            ("match.txt", "two tokens: example example\nEXAMPLE\nother\n"),
            ("ignored.md", "example"),
            (".env", "example"),
        ] {
            std::fs::write(project.join(name), contents).unwrap();
        }
        let workspace = Workspace::open(&project, &root.path().join("state")).unwrap();
        let query = ContentQuery::parse(
            &json!({"output_mode": "count", "file_glob": "*.txt"}),
            "(?i)example",
        )
        .unwrap();
        let result = query
            .search(&workspace, Path::new(""), 0, 20, &CancellationToken::new())
            .unwrap();
        assert_eq!(result["total_count"], 2);
        assert_eq!(result["counts"].as_object().unwrap().len(), 1);
        let file = Path::new(".").join("match.txt");
        assert_eq!(result["counts"][file.to_str().unwrap()], 2);
        assert!(result.get("matches").is_none());
    }
}
