use std::borrow::Cow;
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use hermes_runtime::AdapterError;
use serde::Serialize;
use serde_json::{Value, json};

use crate::directory;
use crate::redact::{KeyLine, PRIVATE_KEY_MARKER, PrivateKeyBlocks};
use crate::workspace::{Workspace, WorkspaceRead};

pub(crate) const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_LINES: usize = 2_000;
const MAX_LINE_CHARS: usize = 2_000;
const MAX_OUTPUT_CHARS: usize = 100_000;
const LARGE_FILE_HINT_BYTES: usize = 512_000;
pub(crate) const UNCHANGED_MESSAGE: &str = concat!(
    "File unchanged since last read. The content from ",
    "the earlier read_file result in this conversation is ",
    "still current — refer to that instead of re-reading."
);

#[derive(Default, Serialize)]
struct Page {
    #[serde(skip)]
    coverage: Option<Range<usize>>,
    content: String,
    total_lines: usize,
    file_size: usize,
    truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    truncated_lines: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
    is_binary: bool,
    is_image: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    not_found: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    truncated_by: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_offset: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    conflict_blocks: Option<usize>,
    #[serde(rename = "_hint", skip_serializing_if = "Option::is_none")]
    advisory: Option<String>,
}

impl Page {
    fn add_advisories(&mut self, limit: usize) {
        let mut opens = 0;
        let mut closes = 0;
        for (_, line) in self.content.lines().filter_map(|line| line.split_once('|')) {
            opens += usize::from(line.starts_with("<<<<<<< "));
            closes += usize::from(line.starts_with(">>>>>>> "));
        }
        let conflicts = opens.min(closes);
        if conflicts > 0 {
            self.conflict_blocks = Some(conflicts);
            self.advisory = Some(format!(
                "{conflicts} unresolved git merge-conflict block(s) (<<<<<<< / ======= / >>>>>>>) in this range. Resolve them (keep one side or combine, delete the markers) before editing around them."
            ));
        } else if self.file_size > LARGE_FILE_HINT_BYTES && limit > 200 && self.truncated {
            let bytes = self.file_size;
            let thousands = (bytes / 1_000) % 1_000;
            let remainder = bytes % 1_000;
            let size = if bytes >= 1_000_000 {
                format!("{},{thousands:03},{remainder:03}", bytes / 1_000_000)
            } else {
                format!("{thousands},{remainder:03}")
            };
            self.advisory = Some(format!(
                "This file is large ({size} bytes). Consider reading only the section you need with offset and limit to keep context usage efficient."
            ));
        }
    }
}

pub fn path(arguments: &Value) -> std::io::Result<PathBuf> {
    let path = arguments
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Workspace::relative_path(path)
}

pub async fn invoke(workspace: Arc<Workspace>, arguments: &Value) -> Result<String, AdapterError> {
    let path = path(arguments)?;
    let raw_path = arguments["path"].as_str().unwrap_or_default().to_owned();
    let offset = arguments.get("offset").and_then(Value::as_i64).unwrap_or(1);
    let limit = arguments
        .get("limit")
        .and_then(Value::as_i64)
        .unwrap_or(MAX_LINES as i64)
        .clamp(1, MAX_LINES as i64) as usize;
    tokio::task::spawn_blocking(move || {
        let failure = match workspace.read(&path, MAX_FILE_BYTES) {
            Ok(WorkspaceRead::File(snapshot)) => {
                let version = snapshot.version();
                if let Some(version) = &version
                    && let Some(hits) = workspace.repeated_read(&path, offset, limit, version)
                {
                    let result = if hits == 1 {
                        json!({
                            "status": "unchanged",
                            "message": UNCHANGED_MESSAGE,
                            "path": raw_path,
                            "dedup": true,
                            "content_returned": false,
                        })
                    } else {
                        let calls = hits.saturating_add(1);
                        json!({
                            "error": format!("BLOCKED: You have called read_file on this exact region {calls} times and the file has NOT changed. STOP calling read_file for this path — the content from your earlier read_file result in this conversation is still current. Proceed with your task using the information you already have."),
                            "path": raw_path,
                            "already_read": calls,
                            "guardrail_refusal": true,
                        })
                    };
                    return Ok(result.to_string());
                }
                let mut page = render(&snapshot.bytes, offset, limit);
                page.add_advisories(limit);
                let output = serde_json::to_string(&page)?;
                if let Some(version) = version && page.error.is_none() {
                    if let Some(coverage) = page.coverage {
                        workspace.record_read(&path, version.clone(), coverage, page.total_lines);
                    }
                    workspace.remember_read(&path, offset, limit, version);
                }
                return Ok(output);
            }
            Ok(WorkspaceRead::Directory { path, handle }) => {
                match directory::list(&path, &handle, MAX_OUTPUT_CHARS) {
                    Ok(listing) => return Ok(serde_json::to_string(&listing)?),
                    Err(error) => error,
                }
            }
            Err(error) => error,
        };
        let not_found = failure.kind() == std::io::ErrorKind::NotFound;
        let error = if not_found {
            format!("File not found: {}", path.display())
        } else {
            format!("Cannot read workspace path: {failure}")
        };
        Ok(serde_json::to_string(&Page {
            error: Some(error),
            not_found,
            ..Page::default()
        })?)
    })
    .await?
}

fn render(bytes: &[u8], offset: i64, limit: usize) -> Page {
    let mut page = Page {
        file_size: bytes.len(),
        ..Page::default()
    };
    if bytes.is_empty() {
        page.hint = Some("File is empty (0 bytes).".into());
        page.coverage = Some(0..0);
        return page;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return binary(page);
    };
    if bytes.contains(&0) {
        return binary(page);
    }

    let lines = text.split_terminator('\n');
    page.total_lines = lines.clone().count();
    let mut limit = limit;
    let start = if offset < 0 {
        let tail = usize::try_from(offset.unsigned_abs()).unwrap_or(usize::MAX);
        limit = limit.min(tail);
        page.total_lines.saturating_sub(tail)
    } else {
        usize::try_from(offset.saturating_sub(1).max(0)).unwrap_or(usize::MAX)
    };
    if start >= page.total_lines {
        let lines = page.total_lines;
        let offset = offset.max(1);
        page.hint = Some(format!(
            "Note: offset {offset} is beyond the end of the file ({lines} lines total). Retry with offset <= {lines}."
        ));
        return page;
    }

    let mut chars = 0;
    let mut keys = PrivateKeyBlocks::default();
    page.coverage = Some(start..start);
    for (index, mut line) in lines.enumerate().take(start + limit) {
        let classification = keys.observe(line);
        if index < start {
            continue;
        }
        match classification {
            KeyLine::Ordinary => {}
            KeyLine::Beginning | KeyLine::Covered => {
                page.coverage = None;
                if matches!(classification, KeyLine::Covered) && index != start {
                    continue;
                }
                line = PRIVATE_KEY_MARKER;
            }
        }
        if index == 0 {
            line = line.strip_prefix('\u{feff}').unwrap_or(line);
        }
        let redacted = crate::redact::file_line(line);
        if matches!(redacted, Cow::Owned(_)) {
            page.coverage = None;
        }
        let line = redacted.as_ref();
        let gutter = format!("{}|", index + 1);
        let (text, suffix) = match line.char_indices().nth(MAX_LINE_CHARS) {
            Some((cut, _)) => {
                page.coverage = None;
                page.truncated_lines = Some(true);
                (&line[..cut], "... [truncated]")
            }
            None => (line, ""),
        };
        let separator = usize::from(!page.content.is_empty());
        chars += gutter.len() + text.chars().count() + suffix.len() + separator;
        if chars > MAX_OUTPUT_CHARS {
            page.truncated = true;
            page.truncated_by = Some("bytes");
            page.next_offset = Some(index + 1);
            page.hint = Some(format!(
                "Output truncated at the 100,000-char read budget after {} line(s) (showing lines {}-{index} of {}). Use offset={} to continue.",
                index - start,
                start + 1,
                page.total_lines,
                index + 1,
            ));
            return page;
        }
        if separator != 0 {
            page.content.push('\n');
        }
        page.content.push_str(&gutter);
        page.content.push_str(text);
        page.content.push_str(suffix);
        if let Some(coverage) = page.coverage.as_mut() {
            coverage.end = index + 1;
        }
    }
    let end = start + limit;
    page.truncated = end < page.total_lines;
    if page.truncated {
        page.hint = Some(format!(
            "Use offset={} to continue reading (showing {}-{end} of {} lines)",
            end + 1,
            start + 1,
            page.total_lines
        ));
    }
    page
}

fn binary(mut page: Page) -> Page {
    page.is_binary = true;
    page.error = Some("Cannot read binary workspace file.".into());
    page
}

/// The tool's model-facing schema.
pub fn definition() -> serde_json::Value {
    serde_json::json!({
        "name": "read_file",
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
    })
}

#[cfg(test)]
mod tests {
    use super::render;

    #[test]
    fn protects_private_key_fragments_across_read_pages() {
        let file = b"before\n-----BEGIN OPENSSH PRIVATE KEY-----\nsynthetic-private-key\n-----END OPENSSH PRIVATE KEY-----\nafter\n";
        assert_eq!(
            render(file, 1, 10).content,
            "1|before\n2|[REDACTED PRIVATE KEY]\n5|after"
        );
        assert_eq!(
            render(file, 3, 3).content,
            "3|[REDACTED PRIVATE KEY]\n5|after"
        );
        assert_eq!(render(file, 3, 1).content, "3|[REDACTED PRIVATE KEY]");
        assert_eq!(
            render(b"-----BEGIN PRIVATE KEY-----\nsynthetic-partial\n", 1, 10).content,
            "1|[REDACTED PRIVATE KEY]"
        );
    }
}
