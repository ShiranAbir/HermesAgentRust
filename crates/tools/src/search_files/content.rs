use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use regex::{Regex, RegexBuilder};
use serde::Serialize;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{Entry, check_cancelled, result_page, walk};
use crate::read_file::MAX_FILE_BYTES;
use crate::redact::{KeyLine, PrivateKeyBlocks};
use crate::workspace::{Workspace, read_regular};

#[derive(Clone, Copy)]
enum ContentMode {
    Lines,
    FilesOnly,
    Count,
}

pub(super) struct ContentQuery {
    regex: Regex,
    file_glob: Option<GlobSet>,
    mode: ContentMode,
    context: usize,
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
            Some("content") | None => ContentMode::Lines,
            _ => return Err("Unknown content search output mode."),
        };
        let context = arguments
            .get("context")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .clamp(0, 1000) as usize;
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
            context,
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
        let mut rows = Vec::new();
        let skipped_files = self.walk_text(workspace, root, cancel, |path, text| {
            if matches!(self.mode, ContentMode::Lines) {
                let observation_limit = last + if self.context == 0 { 1 } else { 201 };
                return self.visit_rows(text, cancel, |line, contents| {
                    matched_lines += 1;
                    if matched_lines > offset && matched_lines <= last {
                        let safe = crate::redact::file_line(contents);
                        rows.push(MatchRow {
                            path: path.to_owned(),
                            line,
                            content: safe.chars().take(500).collect(),
                        });
                    }
                    matched_lines < observation_limit
                });
            }
            let mut count = 0;
            let mut keys = PrivateKeyBlocks::default();
            for line in text.lines() {
                check_cancelled(cancel)?;
                if matches!(keys.observe(line), KeyLine::Ordinary) && self.regex.is_match(line) {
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
                if matches!(self.mode, ContentMode::Count) {
                    counts.insert(path.to_owned(), count);
                } else {
                    files.push(path.to_owned());
                }
            }
            Ok(true)
        })?;
        let total = match self.mode {
            ContentMode::FilesOnly => matched_files,
            ContentMode::Count | ContentMode::Lines => matched_lines,
        };
        let rows_seen = if matches!(self.mode, ContentMode::Lines) {
            matched_lines
        } else {
            matched_files
        };
        let mut result = result_page(total, rows_seen > last, last);
        render_rows(&mut result, rows);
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

    fn visit_rows(
        &self,
        text: &str,
        cancel: &CancellationToken,
        mut show: impl FnMut(usize, &str) -> bool,
    ) -> io::Result<bool> {
        let mut pending: VecDeque<(usize, &str)> = VecDeque::new();
        let mut show_through = 0;
        let mut keys = PrivateKeyBlocks::default();
        for (index, contents) in text.lines().enumerate() {
            check_cancelled(cancel)?;
            let line = index + 1;
            if !matches!(keys.observe(contents), KeyLine::Ordinary) {
                continue;
            }
            while pending
                .front()
                .is_some_and(|(previous, _)| line - previous > self.context)
            {
                pending.pop_front();
            }
            if self.regex.is_match(contents) {
                for (previous, context) in pending.drain(..) {
                    if !show(previous, context) {
                        return Ok(false);
                    }
                }
                show_through = line.saturating_add(self.context);
            }
            if line <= show_through {
                if !show(line, contents) {
                    return Ok(false);
                }
            } else if self.context > 0 {
                pending.push_back((line, contents));
            }
        }
        Ok(true)
    }

    fn walk_text(
        &self,
        workspace: &Workspace,
        root: &Path,
        cancel: &CancellationToken,
        mut visit: impl FnMut(&Path, &str) -> io::Result<bool>,
    ) -> io::Result<bool> {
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
            visit(entry.path, text)
        })?;
        Ok(skipped_files)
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

#[derive(Serialize)]
struct MatchRow {
    path: PathBuf,
    line: usize,
    content: String,
}

fn render_rows(result: &mut Value, matches: Vec<MatchRow>) {
    if matches.is_empty() {
        return;
    }
    if matches.len() < 5
        || matches
            .iter()
            .any(|row| row.path.to_string_lossy().contains(['\n', '\r']))
    {
        result["matches"] = json!(matches);
        return;
    }

    use std::fmt::Write as _;

    let mut text = String::new();
    let mut previous = None::<&Path>;
    for row in &matches {
        if previous != Some(row.path.as_path()) {
            writeln!(text, "{}", row.path.display()).expect("write to a string");
            previous = Some(&row.path);
        }
        writeln!(text, "  {}: {}", row.line, row.content.trim_end()).expect("write to a string");
    }
    text.pop();
    result["matches_format"] = json!(
        "path-grouped: each file path on its own line, followed by indented '<line>: <content>' rows for matches in that file"
    );
    result["matches_text"] = json!(text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_pages_matching_lines_with_shared_workspace_redaction() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        std::fs::create_dir(&project).unwrap();
        for (name, contents) in [
            (
                "match.txt",
                "two tokens: example example\nEXAMPLE ghp_Ab1cAb1cAb1cAb1cAb1c\nother\n",
            ),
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

        let query = ContentQuery::parse(&json!({"file_glob": "*.txt"}), "(?i)example").unwrap();
        let cancellation = CancellationToken::new();
        let first = query
            .search(&workspace, Path::new(""), 0, 1, &cancellation)
            .unwrap();
        assert_eq!(first["truncated"], true);
        assert_eq!(first["total_count"], 2);
        assert_eq!(first["matches"][0]["line"], 1);
        let second = query
            .search(&workspace, Path::new(""), 1, 1, &cancellation)
            .unwrap();
        assert_eq!(second["matches"][0]["line"], 2);
        assert_eq!(second["matches"][0]["content"], "EXAMPLE «redacted:ghp_…»");

        let context =
            ContentQuery::parse(&json!({"file_glob": "*.txt", "context": 1}), "(?i)example")
                .unwrap();
        let page = context
            .search(&workspace, Path::new(""), 1, 1, &cancellation)
            .unwrap();
        assert_eq!(page["total_count"], 3);
        assert_eq!(page["matches"][0]["line"], 2);
        assert_eq!(page["matches"][0]["content"], "EXAMPLE «redacted:ghp_…»");
    }

    #[test]
    fn excludes_private_key_lines_from_search_modes() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(
            project.join("mixed.txt"),
            "-----BEGIN PGP PRIVATE KEY BLOCK-----\nneedle in a private key\n-----END PGP PRIVATE KEY BLOCK-----\nneedle in ordinary text\n",
        ).unwrap();
        let workspace = Workspace::open(&project, &root.path().join("state")).unwrap();
        let cancellation = CancellationToken::new();
        let search = |mode| {
            ContentQuery::parse(&json!({"output_mode":mode}), "needle")
                .unwrap()
                .search(&workspace, Path::new(""), 0, 20, &cancellation)
                .unwrap()
        };
        assert_eq!(search("content")["matches"][0]["line"], 4);
        assert_eq!(search("content")["total_count"], 1);
        assert_eq!(search("count")["total_count"], 1);
    }
}
