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
    // Keep literal matching first and avoid collecting spans on this common path.
    // `match_indices` has Python `re.finditer`'s non-overlapping behavior.
    let mut exact = content.match_indices(edit.old);
    let changed = if exact.next().is_some() {
        let count = if edit.all {
            1 + exact.count()
        } else if exact.next().is_some() {
            return Err(ambiguous_match_error());
        } else {
            1
        };
        let removed = count
            .checked_mul(edit.old.len())
            .and_then(|bytes| content.len().checked_sub(bytes))
            .ok_or_else(file_size_error)?;
        let added = count
            .checked_mul(edit.new.len())
            .and_then(|bytes| removed.checked_add(bytes))
            .ok_or_else(file_size_error)?;
        ensure_file_size(added)?;
        content.replacen(edit.old, edit.new, count)
    } else {
        let spans = line_trimmed_matches(content, edit.old)?;
        if spans.is_empty() {
            return Err(io::Error::other(
                "Could not find a match for old_string in the file",
            ));
        }
        if spans_overlap(&spans) {
            return Err(io::Error::other(
                "line_trimmed matches overlap; provide more context to identify a safe edit",
            ));
        }
        if spans.len() > 1 && !edit.all {
            return Err(ambiguous_match_error());
        }
        build_line_trimmed_result(content, edit.old, edit.new, &spans)?
    };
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

/// Return the original-content spans for Python's `line_trimmed` strategy.
/// A span includes the full original lines (and internal line feeds), so
/// indentation, trailing whitespace, and the final line ending remain intact.
const MAX_LINE_TRIMMED_LINES: usize = 262_144;

fn line_trimmed_matches(content: &str, pattern: &str) -> io::Result<Vec<(usize, usize)>> {
    let content_line_count = content.split('\n').count();
    let pattern_line_count = pattern.split('\n').count();
    if pattern_line_count > content_line_count {
        return Ok(Vec::new());
    }
    if content_line_count > MAX_LINE_TRIMMED_LINES || pattern_line_count > MAX_LINE_TRIMMED_LINES {
        return Err(io::Error::other(
            "line_trimmed match exceeds the safe line-count limit",
        ));
    }
    let content_lines = content.split('\n').collect::<Vec<_>>();
    let pattern_lines = pattern.split('\n').collect::<Vec<_>>();
    let width = pattern_lines.len();
    if width == 0 || width > content_lines.len() {
        return Ok(Vec::new());
    }
    let mut starts = Vec::with_capacity(content_lines.len());
    let mut offset = 0;
    for line in &content_lines {
        starts.push(offset);
        offset += line.len() + 1;
    }
    let mut matches = Vec::new();
    for index in 0..=content_lines.len() - width {
        if !content_lines[index..index + width]
            .iter()
            .zip(&pattern_lines)
            .all(|(actual, wanted)| actual.trim() == wanted.trim())
        {
            continue;
        }
        let start = starts[index];
        let end = if index + width < content_lines.len() {
            starts[index + width] - 1
        } else {
            content.len()
        };
        matches.push((start, end));
    }
    Ok(matches)
}

fn spans_overlap(spans: &[(usize, usize)]) -> bool {
    spans.windows(2).any(|pair| pair[0].1 > pair[1].0)
}

fn ambiguous_match_error() -> io::Error {
    io::Error::other(
        "old_string matches multiple locations. Include surrounding text to find one location or set replace_all.",
    )
}

fn file_size_error() -> io::Error {
    io::Error::other("patch would exceed the workspace file size limit")
}

fn ensure_file_size(size: usize) -> io::Result<()> {
    if u64::try_from(size).unwrap_or(u64::MAX) > MAX_FILE_BYTES {
        return Err(file_size_error());
    }
    Ok(())
}

struct Indentation<'old, 'file> {
    old: &'old str,
    file: &'file str,
}

fn indentation<'old, 'file>(
    region: &'file str,
    old: &'old str,
) -> Option<Indentation<'old, 'file>> {
    let old_line = old.split('\n').find(|line| !line.trim().is_empty())?;
    let file_line = region.split('\n').find(|line| !line.trim().is_empty())?;
    let old_indent = old_line.len() - old_line.trim_start_matches([' ', '\t']).len();
    let file_indent = file_line.len() - file_line.trim_start_matches([' ', '\t']).len();
    let old_prefix = &old_line[..old_indent];
    let file_prefix = &file_line[..file_indent];
    if old_prefix == file_prefix {
        None
    } else {
        Some(Indentation {
            old: old_prefix,
            file: file_prefix,
        })
    }
}

fn for_each_replacement_piece(
    region: &str,
    old: &str,
    new: &str,
    mut visit: impl FnMut(&str) -> io::Result<()>,
) -> io::Result<()> {
    let plan = indentation(region, old);
    for (index, line) in new.split('\n').enumerate() {
        if index > 0 {
            visit("\n")?;
        }
        if let Some(plan) = &plan
            && !line.trim().is_empty()
        {
            visit(plan.file)?;
            let rest = line
                .strip_prefix(plan.old)
                .unwrap_or_else(|| line.trim_start_matches([' ', '\t']));
            visit(rest)?;
        } else {
            visit(line)?;
        }
    }
    Ok(())
}

fn replacement_size(region: &str, old: &str, new: &str) -> io::Result<usize> {
    let mut length = 0usize;
    for_each_replacement_piece(region, old, new, |piece| {
        length = length
            .checked_add(piece.len())
            .ok_or_else(file_size_error)?;
        ensure_file_size(length)
    })?;
    Ok(length)
}

fn build_line_trimmed_result(
    content: &str,
    old: &str,
    new: &str,
    spans: &[(usize, usize)],
) -> io::Result<String> {
    let mut output_size = 0usize;
    let mut cursor = 0usize;
    for &(start, end) in spans {
        output_size = output_size
            .checked_add(start - cursor)
            .ok_or_else(file_size_error)?;
        ensure_file_size(output_size)?;
        let replacement = replacement_size(&content[start..end], old, new)?;
        output_size = output_size
            .checked_add(replacement)
            .ok_or_else(file_size_error)?;
        ensure_file_size(output_size)?;
        cursor = end;
    }
    output_size = output_size
        .checked_add(content.len() - cursor)
        .ok_or_else(file_size_error)?;
    ensure_file_size(output_size)?;

    let limit = usize::try_from(MAX_FILE_BYTES).unwrap_or(usize::MAX);
    let mut output = String::with_capacity(output_size);
    cursor = 0;
    for &(start, end) in spans {
        append_bounded(&mut output, &content[cursor..start], limit)?;
        for_each_replacement_piece(&content[start..end], old, new, |piece| {
            append_bounded(&mut output, piece, limit)
        })?;
        cursor = end;
    }
    append_bounded(&mut output, &content[cursor..], limit)?;
    debug_assert_eq!(output.len(), output_size);
    Ok(output)
}

fn append_bounded(output: &mut String, piece: &str, limit: usize) -> io::Result<()> {
    let length = output
        .len()
        .checked_add(piece.len())
        .filter(|length| *length <= limit)
        .ok_or_else(file_size_error)?;
    output.push_str(piece);
    debug_assert_eq!(output.len(), length);
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::{build_line_trimmed_result, line_trimmed_matches, spans_overlap};
    use crate::read_file::MAX_FILE_BYTES;

    #[test]
    fn line_trimmed_spans_cover_original_layout() {
        let content = "  fn greet() {\n    return 1;   \n}\n";
        let pattern = "fn greet() {\n  return 1;\n}";
        let spans = line_trimmed_matches(content, pattern).unwrap();
        assert_eq!(spans.len(), 1);
        assert_eq!(
            &content[spans[0].0..spans[0].1],
            "  fn greet() {\n    return 1;   \n}"
        );
        assert_eq!(
            build_line_trimmed_result(content, pattern, "fn greet() {\n  return 2;\n}", &spans)
                .unwrap(),
            "  fn greet() {\n    return 2;\n  }\n"
        );
    }

    #[test]
    fn long_whitespace_anchor_uses_the_original_span_size() {
        let content = "x";
        let old = format!("{}x", " ".repeat(128));
        assert!(old.len() > content.len());
        let spans = line_trimmed_matches(content, &old).unwrap();
        assert_eq!(spans, [(0, 1)]);
        assert_eq!(
            build_line_trimmed_result(content, &old, "y", &spans).unwrap(),
            "y"
        );
    }

    #[test]
    fn overlapping_line_windows_are_rejected() {
        let spans = line_trimmed_matches(" x \n x \n x \n", "x\nx").unwrap();
        assert_eq!(spans.len(), 2);
        assert!(spans_overlap(&spans));
        assert!(!spans_overlap(&[(0, 2), (2, 4)]));
    }

    #[test]
    fn replace_all_indentation_expansion_is_bounded_before_building() {
        let indent = " ".repeat((MAX_FILE_BYTES as usize / 4) + 16);
        let content = format!("{indent}x\n{indent}x");
        assert!(content.len() < MAX_FILE_BYTES as usize);
        let spans = line_trimmed_matches(&content, "x ").unwrap();
        assert_eq!(spans.len(), 2);
        let error = build_line_trimmed_result(&content, "x ", "x\nx", &spans).unwrap_err();
        assert!(error.to_string().contains("file size limit"));
    }
}
