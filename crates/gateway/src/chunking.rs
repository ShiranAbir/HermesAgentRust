//! Markdown-aware message chunking behind upstream `BasePlatformAdapter.truncate_message`.
//!
//! Ports `gateway/platforms/base_chunking.py` and its table/fence helpers in
//! `gateway/platforms/helpers.py` at `403e21026342e4fb5856fee10926213e10b9e678`. A split
//! inside a fence closes and reopens it, inline code spans and Markdown links stay whole, a
//! pipe table moves to the next chunk when it fits or splits between rows and repeats its
//! header, and multi-chunk output carries `(1/3)` indicators.

use std::sync::LazyLock;

use regex::Regex;

/// Upstream `TABLE_SEPARATOR_RE`.
static TABLE_SEPARATOR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*){1,}\|?\s*$")
        .expect("table separator pattern")
});

/// Room for `" (XXX/XXX)"` once MarkdownV2-escaped to `" \(XXX/XXX\)"`.
const INDICATOR_RESERVE: usize = 12;
const FENCE_CLOSE: &str = "\n```";

/// UTF-16 code units in `text` — Telegram's 4 096 limit counts those, so astral characters
/// cost two units although `chars().count()` counts one.
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Split `content` into chunks of at most `max_length` characters.
pub fn chunk_markdown_message(content: &str, max_length: usize) -> Vec<String> {
    chunk_markdown_message_with(content, max_length, |text| text.chars().count())
}

/// Split `content` into chunks of at most `max_length` `measure` units (UTF-16 units for
/// Telegram).
pub fn chunk_markdown_message_with(
    content: &str,
    max_length: usize,
    measure: impl Fn(&str) -> usize,
) -> Vec<String> {
    if measure(content) <= max_length {
        return vec![content.to_owned()];
    }
    let mut chunks = Vec::new();
    let mut remaining: Vec<char> = content.chars().collect();
    let mut carry_lang: Option<String> = None;
    let mut carry_header: Option<String> = None;
    while !remaining.is_empty() {
        let prefix = match (&carry_lang, &carry_header) {
            (Some(lang), _) => format!("```{lang}\n"),
            (None, Some(header)) => format!("{header}\n"),
            _ => String::new(),
        };
        let mut headroom =
            max_length.saturating_sub(INDICATOR_RESERVE + measure(&prefix) + measure(FENCE_CLOSE));
        if headroom < 1 {
            headroom = std::cmp::max(1, max_length / 2);
        }
        let remaining_text: String = remaining.iter().collect();
        if measure(&prefix) + measure(&remaining_text)
            <= max_length.saturating_sub(INDICATOR_RESERVE)
        {
            let mut final_chunk = format!("{prefix}{remaining_text}");
            if let Some(lang) = &carry_lang
                && fence_state_after(&remaining_text, true, lang.clone()).0
            {
                final_chunk.push_str(FENCE_CLOSE);
            }
            chunks.push(final_chunk);
            break;
        }
        let cp_limit = custom_unit_to_cp(&remaining, headroom, &measure);
        let region = &remaining[..cp_limit];
        let mut split_at = region
            .iter()
            .rposition(|&character| character == '\n')
            .unwrap_or(0);
        if split_at < cp_limit / 2 {
            split_at = region
                .iter()
                .rposition(|&character| character == ' ')
                .unwrap_or(0);
        }
        if split_at < 1 {
            split_at = std::cmp::max(1, cp_limit);
        }
        // Retreat out of an inline code span or an open Markdown link. The guards settle to a
        // fixed point; every move strictly decreases the split, so it terminates.
        loop {
            let candidate: String = remaining[..split_at].iter().collect();
            let mut moved = false;
            let backticks = candidate.matches('`').count() - candidate.matches("\\`").count();
            if backticks % 2 == 1 {
                let mut last_backtick = rfind_cp(&candidate, '`');
                while let Some(backtick) = last_backtick {
                    if backtick == 0 || candidate.chars().nth(backtick - 1) != Some('\\') {
                        break;
                    }
                    last_backtick = rfind_cp_before(&candidate, '`', backtick);
                }
                if let Some(backtick) = last_backtick
                    && backtick > 0
                {
                    let safe_split = rfind_cp_before(&candidate, ' ', backtick)
                        .max(rfind_cp_before(&candidate, '\n', backtick));
                    if let Some(safe) = safe_split
                        && safe > cp_limit / 4
                    {
                        split_at = safe;
                        moved = true;
                    }
                }
            }
            if let Some(bracket) = open_link_bracket(&candidate)
                && bracket > 0
            {
                let safe_split = rfind_cp_before(&candidate, ' ', bracket)
                    .max(rfind_cp_before(&candidate, '\n', bracket));
                if let Some(safe) = safe_split
                    && safe > cp_limit / 4
                {
                    split_at = safe;
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        let head: String = remaining[..split_at].iter().collect();
        let in_code = fence_state_after(
            &head,
            carry_lang.is_some(),
            carry_lang.clone().unwrap_or_default(),
        )
        .0;
        if !in_code {
            if carry_header.is_some() {
                let combined = format!("{prefix}{}", remaining.iter().collect::<String>());
                let offset = prefix.chars().count() + split_at;
                let row_start = table_row_start(&combined, offset);
                let adjusted = row_start.saturating_sub(prefix.chars().count());
                if adjusted >= 1 {
                    split_at = adjusted;
                }
            } else {
                split_at = table_row_start(&remaining.iter().collect::<String>(), split_at);
            }
            split_at =
                table_rollback_point(&remaining.iter().collect::<String>(), split_at, |text| {
                    measure(text) <= max_length.saturating_sub(INDICATOR_RESERVE)
                });
        }
        let chunk_body: String = remaining[..split_at].iter().collect();
        let rest: String = remaining[split_at..].iter().collect();
        let rest = rest.trim_start().to_owned();
        let full_chunk = format!("{prefix}{chunk_body}");
        let (still_in_code, lang) = fence_state_after(
            &chunk_body,
            carry_lang.is_some(),
            carry_lang.clone().unwrap_or_default(),
        );
        carry_lang = if still_in_code { Some(lang) } else { None };
        carry_header = if still_in_code {
            None
        } else {
            table_header_to_repeat(&full_chunk, &rest, max_length / 4, &measure)
        };
        chunks.push(if still_in_code {
            format!("{full_chunk}{FENCE_CLOSE}")
        } else {
            full_chunk
        });
        remaining = rest.chars().collect();
    }
    if chunks.len() > 1 {
        let total = chunks.len();
        chunks = chunks
            .into_iter()
            .enumerate()
            .map(|(index, chunk)| format!("{chunk} ({}/{})", index + 1, total))
            .collect();
    }
    chunks
}

/// Largest codepoint offset `n` with `measure(text[..n]) <= budget` (binary search).
fn custom_unit_to_cp(chars: &[char], budget: usize, measure: &impl Fn(&str) -> usize) -> usize {
    let text: String = chars.iter().collect();
    if measure(&text) <= budget {
        return chars.len();
    }
    let (mut low, mut high) = (0usize, chars.len());
    while low < high {
        let middle = (low + high).div_ceil(2);
        let prefix: String = chars[..middle].iter().collect();
        if measure(&prefix) <= budget {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    low
}

/// Last codepoint index of `needle` in `text`, or `None`.
fn rfind_cp(text: &str, needle: char) -> Option<usize> {
    text.chars()
        .collect::<Vec<_>>()
        .iter()
        .rposition(|character| *character == needle)
}

/// Last codepoint index of `needle` before `end`, or `None`.
fn rfind_cp_before(text: &str, needle: char, end: usize) -> Option<usize> {
    text.chars()
        .take(end)
        .collect::<Vec<_>>()
        .iter()
        .rposition(|character| *character == needle)
}

/// Index of the `[` opening a Markdown link still unclosed at `text`'s end.
fn open_link_bracket(text: &str) -> Option<usize> {
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    let mut open_at = None;
    let mut in_destination = false;
    while index < chars.len() {
        let character = chars[index];
        if character == '\\' {
            index += 2;
            continue;
        }
        if in_destination {
            if character == ')' {
                in_destination = false;
                open_at = None;
            }
        } else if character == '[' {
            if open_at.is_none() {
                open_at = Some(index);
            }
        } else if character == ']' {
            if open_at.is_some() && chars.get(index + 1) == Some(&'(') {
                in_destination = true;
                index += 1;
            } else {
                open_at = None;
            }
        }
        index += 1;
    }
    open_at
}

/// Final `(in_code, lang)` after walking `text` line by line.
fn fence_state_after(text: &str, mut in_code: bool, mut lang: String) -> (bool, String) {
    for line in text.split('\n') {
        let stripped = line.trim();
        if let Some(tag) = stripped.strip_prefix("```") {
            if in_code {
                in_code = false;
                lang.clear();
            } else {
                in_code = true;
                lang = tag.split_whitespace().next().unwrap_or("").to_owned();
            }
        }
    }
    (in_code, lang)
}

/// Whether `line` could plausibly be a table data row.
fn is_table_row(line: &str) -> bool {
    line.trim().contains('|')
}

/// Index of the header row of the pipe table containing `lines[i]`, else `None`.
fn table_header_above(lines: &[&str], mut index: usize) -> Option<usize> {
    while index >= 1 && is_table_row(lines[index]) {
        if TABLE_SEPARATOR_RE.is_match(lines[index]) && is_table_row(lines[index - 1]) {
            return Some(index - 1);
        }
        index -= 1;
    }
    None
}

/// Whether a split between `head` and `tail` lands inside a pipe table.
fn split_inside_table(head: &str, tail: &str) -> bool {
    let head_line = head
        .trim_end_matches('\n')
        .rsplit('\n')
        .next()
        .unwrap_or("");
    let tail_line = tail.trim_start().split('\n').next().unwrap_or("");
    is_table_row(head_line) && is_table_row(tail_line)
}

/// The newline before the table row a mid-line split falls in, so a row that fits a fresh
/// chunk is never cut inside a cell.
fn table_row_start(text: &str, split_at: usize) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let newline = rfind_cp_before(text, '\n', split_at);
    let at_split = chars.get(split_at).copied();
    if newline.is_none_or(|index| index < 1) || at_split.is_none_or(|character| character == '\n') {
        return split_at;
    }
    let line_end = chars
        .iter()
        .enumerate()
        .skip(split_at)
        .find(|(_, character)| **character == '\n')
        .map_or(chars.len(), |(index, _)| index);
    let line_text: String = chars[..line_end].iter().collect();
    let lines: Vec<&str> = line_text.split('\n').collect();
    if table_header_above(&lines, lines.len().saturating_sub(1)).is_some() {
        newline.unwrap_or(split_at)
    } else {
        split_at
    }
}

/// When `text[..split_at]` ends inside a pipe table that fits whole in a fresh chunk, the
/// offset of its header line so the table moves intact; else `split_at`.
fn table_rollback_point(text: &str, split_at: usize, fits: impl Fn(&str) -> bool) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let head: String = chars[..split_at].iter().collect();
    let tail: String = chars[split_at..].iter().collect();
    if !split_inside_table(&head, &tail) {
        return split_at;
    }
    let head_lines: Vec<&str> = head.split('\n').collect();
    let tail_first = tail.trim_start().split('\n').next().unwrap_or("");
    let mut lines = head_lines.clone();
    lines.push(tail_first);
    let Some(header) = table_header_above(&lines, lines.len() - 1) else {
        return split_at;
    };
    if header == 0 {
        return split_at;
    }
    let start = lines[..header].join("\n").chars().count() + 1;
    if header >= head_lines.len().saturating_sub(2) {
        return start;
    }
    let mut end = start;
    let rest: String = chars[start..].iter().collect();
    for line in rest.split('\n') {
        if !is_table_row(line) {
            break;
        }
        end += line.chars().count() + 1;
    }
    let end = end.min(chars.len());
    let block: String = chars[start..end].iter().collect();
    if fits(block.trim_end_matches('\n')) {
        start
    } else {
        split_at
    }
}

/// Header and separator lines to prepend to `rest` when `chunk` ended mid-table.
fn table_header_to_repeat(
    chunk: &str,
    rest: &str,
    max_units: usize,
    measure: &impl Fn(&str) -> usize,
) -> Option<String> {
    if !split_inside_table(chunk, rest) {
        return None;
    }
    let lines: Vec<&str> = chunk.trim_end_matches('\n').split('\n').collect();
    let header = table_header_above(&lines, lines.len().saturating_sub(1))?;
    let block = format!("{}\n{}", lines[header], lines[header + 1]);
    if measure(&block) <= max_units {
        Some(block)
    } else {
        None
    }
}

/// Upstream `_SENTENCE_END_NEWLINE_RE`: a newline after sentence-ending punctuation.
static SENTENCE_END_NEWLINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[。！？.!?]\n").expect("sentence-end pattern"));

/// Whether `text` ends inside an unclosed ``` code fence.
pub fn text_has_unclosed_fence(text: &str) -> bool {
    text.split('\n')
        .filter(|line| line.starts_with("```"))
        .count()
        % 2
        == 1
}

/// Whether `line` is a pipe table row with outer pipes.
fn is_pipe_row(line: &str) -> bool {
    let stripped = line.trim();
    stripped.starts_with('|') && stripped.ends_with('|')
}

/// Whether the last non-empty line is a pipe table row.
pub fn text_ends_with_table_row(text: &str) -> bool {
    text.trim_end()
        .split('\n')
        .next_back()
        .is_some_and(is_pipe_row)
}

/// Whether an atomic block is a code block (starts with ```).
pub fn is_fence_atom(text: &str) -> bool {
    text.trim_start().starts_with("```")
}

/// Whether an atomic block is a table (first line is a pipe row).
pub fn is_table_atom(text: &str) -> bool {
    text.split('\n').next().is_some_and(is_pipe_row)
}

/// Split at the nearest paragraph boundary within `max_chars`; `head + tail == text` always
/// holds. Priority: blank line, then a newline after sentence-ending punctuation, then the last
/// newline, then a forced split at the window boundary.
pub fn split_at_paragraph_boundary(
    text: &str,
    max_chars: usize,
    measure: impl Fn(&str) -> usize,
) -> (String, String) {
    if measure(text) <= max_chars {
        return (text.to_owned(), String::new());
    }
    let chars: Vec<char> = text.chars().collect();
    let budget = custom_unit_to_cp(&chars, max_chars, &measure);
    let window: String = chars[..budget].iter().collect();
    let paragraph = window.rfind("\n\n");
    let sentence_end = SENTENCE_END_NEWLINE_RE
        .find_iter(&window)
        .last()
        .map(|m| window[..m.end()].chars().count());
    let cut = match paragraph {
        Some(position) if position > 0 => window[..position].chars().count() + 2,
        _ => sentence_end.unwrap_or(0),
    };
    let cut = if cut == 0 {
        match window.rfind('\n') {
            Some(position) if position > 0 => window[..position].chars().count() + 1,
            _ => window.chars().count(),
        }
    } else {
        cut
    };
    let head: String = chars[..cut].iter().collect();
    let tail: String = chars[cut..].iter().collect();
    (head, tail)
}

/// Split Markdown into indivisible atoms: fenced code blocks, pipe tables and paragraphs.
/// Blank lines belong to no atom.
pub fn split_markdown_atoms(text: &str) -> Vec<String> {
    fn flush(current: &mut Vec<&str>, atoms: &mut Vec<String>) {
        if !current.is_empty() {
            let atom = current.join("\n");
            if !atom.trim().is_empty() {
                atoms.push(atom);
            }
            current.clear();
        }
    }

    let mut atoms = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut in_fence = false;
    for line in text.split('\n') {
        if in_fence {
            current.push(line);
            if line.starts_with("```") {
                in_fence = false;
                flush(&mut current, &mut atoms);
            }
        } else if line.starts_with("```") {
            flush(&mut current, &mut atoms);
            in_fence = true;
            current.push(line);
        } else if line.trim().is_empty() {
            flush(&mut current, &mut atoms);
        } else {
            if current
                .last()
                .is_some_and(|previous| is_pipe_row(previous) != is_pipe_row(line))
            {
                flush(&mut current, &mut atoms);
            }
            current.push(line);
        }
    }
    flush(&mut current, &mut atoms);
    atoms
}

/// `"\n"` when the boundary sits at a code fence or a continued table, else `"\n\n"`.
pub fn infer_block_separator(previous: &str, next: &str) -> &'static str {
    let previous_trimmed = previous.trim_end();
    let next_trimmed = next.trim_start();
    if previous_trimmed.ends_with("```") || next_trimmed.starts_with("```") {
        return "\n";
    }
    if text_ends_with_table_row(previous)
        && !next_trimmed.is_empty()
        && next_trimmed.split('\n').next().is_some_and(is_pipe_row)
    {
        return "\n";
    }
    "\n\n"
}

/// Rejoin chunks truncated mid-fence: while chunk `i` has an unclosed fence and a successor
/// exists, merge the successor in via [`infer_block_separator`].
pub fn merge_streaming_fences(chunks: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    let mut index = 0;
    while index < chunks.len() {
        let mut current = chunks[index].clone();
        while text_has_unclosed_fence(&current) && index + 1 < chunks.len() {
            current = format!(
                "{current}{}{}",
                infer_block_separator(&current, &chunks[index + 1]),
                chunks[index + 1]
            );
            index += 1;
        }
        result.push(current);
        index += 1;
    }
    result
}

/// Close orphaned ``` fences at each chunk boundary and reopen them (with the original language
/// tag) on the next, so every chunk is fence-balanced alone.
pub fn balance_fences_across_chunks(chunks: &[String]) -> Vec<String> {
    if chunks.len() <= 1 {
        return chunks.to_vec();
    }
    let mut out = Vec::new();
    let mut carry_lang: Option<String> = None;
    for chunk in chunks {
        let body = match &carry_lang {
            Some(lang) => format!("```{lang}\n{chunk}"),
            None => chunk.clone(),
        };
        let (in_code, lang) = fence_state_after(
            chunk,
            carry_lang.is_some(),
            carry_lang.clone().unwrap_or_default(),
        );
        carry_lang = if in_code { Some(lang) } else { None };
        out.push(if in_code {
            format!("{body}\n```")
        } else {
            body
        });
    }
    out
}

/// Greedily pack blocks into chunks of at most `max_length`, joined with `separator`. An
/// oversized block is emitted as-is.
pub fn greedy_pack_blocks(
    blocks: &[String],
    max_length: usize,
    measure: impl Fn(&str) -> usize,
    separator: &str,
) -> Vec<String> {
    let mut packed = Vec::new();
    let mut current = String::new();
    for block in blocks {
        let candidate = if current.is_empty() {
            block.clone()
        } else {
            format!("{current}{separator}{block}")
        };
        if measure(&candidate) <= max_length {
            current = candidate;
            continue;
        }
        if !current.is_empty() {
            packed.push(std::mem::take(&mut current));
        }
        if measure(block) <= max_length {
            current = block.clone();
        } else {
            packed.push(block.clone());
        }
    }
    if !current.is_empty() {
        packed.push(current);
    }
    packed
}

/// Newline-preferred splitting (stream-consumer derived), reserving headroom for fence markers
/// a balancing pass may add.
fn chunk_newline_preferred(
    text: &str,
    limit: usize,
    measure: &impl Fn(&str) -> usize,
) -> Vec<String> {
    if measure(text) <= limit {
        return vec![text.to_owned()];
    }
    let split_limit = if text.contains("```") {
        std::cmp::max(std::cmp::max(limit.saturating_sub(16), limit / 2), 1)
    } else {
        limit
    };
    let mut chunks = Vec::new();
    let mut remaining = text.to_owned();
    while measure(&remaining) > split_limit {
        let chars: Vec<char> = remaining.chars().collect();
        let budget = custom_unit_to_cp(&chars, split_limit, measure);
        let region: String = chars[..budget].iter().collect();
        let mut split_at = match region.rfind('\n') {
            Some(byte) => region[..byte].chars().count(),
            None => budget,
        };
        if split_at < budget / 2 {
            split_at = budget;
        }
        chunks.push(chars[..split_at].iter().collect());
        remaining = chars[split_at..]
            .iter()
            .collect::<String>()
            .trim_start_matches('\n')
            .to_owned();
    }
    if !remaining.is_empty() {
        chunks.push(remaining);
    }
    chunks
}

/// Yuanbao-derived paragraph/atom chunking: greedy merge, indivisible oversized fences/tables,
/// then split oversized divisible chunks at paragraph boundaries and merge small neighbours.
fn chunk_markdown_paragraphs(
    text: &str,
    max_chars: usize,
    measure: &impl Fn(&str) -> usize,
) -> Vec<String> {
    if measure(text) <= max_chars {
        return vec![text.to_owned()];
    }
    let mut chunks = Vec::new();
    let mut indivisible = Vec::new();
    let mut current_parts: Vec<String> = Vec::new();
    let mut current_len = 0;
    for atom in split_markdown_atoms(text) {
        let atom_len = measure(&atom);
        let mut separator_len = if current_parts.is_empty() { 0 } else { 2 };
        if current_len + separator_len + atom_len > max_chars && !current_parts.is_empty() {
            chunks.push(current_parts.join("\n\n"));
            current_parts.clear();
            current_len = 0;
            separator_len = 0;
        }
        if current_parts.is_empty()
            && atom_len > max_chars
            && (is_fence_atom(&atom) || is_table_atom(&atom))
        {
            indivisible.push(true);
            chunks.push(atom);
            continue;
        }
        current_parts.push(atom);
        current_len += separator_len + atom_len;
    }
    if !current_parts.is_empty() {
        chunks.push(current_parts.join("\n\n"));
    }
    let mut result = Vec::new();
    for (index, chunk) in chunks.into_iter().enumerate() {
        if measure(&chunk) <= max_chars
            || indivisible.get(index).copied().unwrap_or(false)
            || text_has_unclosed_fence(&chunk)
        {
            result.push(chunk);
            continue;
        }
        let mut remaining = chunk;
        while measure(&remaining) > max_chars {
            let (head, tail) = split_at_paragraph_boundary(&remaining, max_chars, measure);
            let (head, next) = if head.is_empty() {
                let chars: Vec<char> = remaining.chars().collect();
                let cut = custom_unit_to_cp(&chars, max_chars, measure).max(1);
                (
                    chars[..cut].iter().collect::<String>(),
                    chars[cut..].iter().collect::<String>(),
                )
            } else {
                (head, tail)
            };
            if !head.is_empty() {
                result.push(head);
            }
            remaining = next;
        }
        if !remaining.is_empty() {
            result.push(remaining);
        }
    }
    let mut merged: Vec<String> = Vec::new();
    for chunk in result {
        if merged.is_empty() {
            merged.push(chunk);
            continue;
        }
        let combined = format!("{}\n\n{}", merged.last().unwrap(), chunk);
        if measure(&combined) <= max_chars {
            *merged.last_mut().unwrap() = combined;
        } else {
            merged.push(chunk);
        }
    }
    merged.retain(|chunk| !chunk.is_empty());
    merged
}

/// Split Markdown into chunks of at most `limit`, respecting fences. `prefer_paragraphs` uses the
/// Yuanbao atom pipeline; otherwise newline-preferred hard splitting. `balance_fences` closes and
/// reopens fences at chunk boundaries so each chunk renders standalone.
pub fn split_text_fence_aware(
    text: &str,
    limit: usize,
    measure: impl Fn(&str) -> usize,
    prefer_paragraphs: bool,
    balance_fences: bool,
) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let chunks = if prefer_paragraphs {
        chunk_markdown_paragraphs(text, limit, &measure)
    } else {
        chunk_newline_preferred(text, limit, &measure)
    };
    if balance_fences {
        balance_fences_across_chunks(&chunks)
    } else {
        chunks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_indicator(chunk: &str) -> String {
        static INDICATOR: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\s*\(\d+/\d+\)$").expect("indicator pattern"));
        INDICATOR.replace(chunk, "").into_owned()
    }

    #[test]
    fn short_and_exact_messages_stay_in_one_chunk() {
        assert_eq!(
            chunk_markdown_message("Hello world", 100),
            vec!["Hello world"]
        );
        let message = "x".repeat(100);
        assert_eq!(chunk_markdown_message(&message, 100), vec![message]);
    }

    #[test]
    fn pathological_small_limits_terminate_and_keep_every_character() {
        for max_length in [0, 1, 2] {
            let chunks = chunk_markdown_message("abcdefghij", max_length);
            assert!(!chunks.is_empty());
            let reassembled: String = chunks.iter().map(|chunk| strip_indicator(chunk)).collect();
            for character in "abcdefghij".chars() {
                assert!(
                    reassembled.contains(character),
                    "lost {character} at {max_length}"
                );
            }
        }
    }

    #[test]
    fn a_fence_reopens_with_its_language_tag() {
        let message = format!(
            "Start\n```javascript\n{}```\nEnd",
            "console.log('x');\n".repeat(80)
        );
        let chunks = chunk_markdown_message(&message, 300);
        assert!(chunks.len() > 1);
        assert!(
            chunks[1..]
                .iter()
                .any(|chunk| chunk.contains("```javascript")),
            "{chunks:?}"
        );
    }

    #[test]
    fn a_split_retreats_before_a_markdown_link() {
        let link = "[Mission Control issue 7](https://example.invalid/projects/synthetic/issues/7)";
        let content = format!("{}{link}", "w ".repeat(2024));
        let chunks = chunk_markdown_message(&content, 4096);
        assert!(chunks.len() > 1);
        assert!(
            chunks.iter().any(|chunk| chunk.contains(link)),
            "{chunks:?}"
        );
        assert!(chunks.iter().all(|chunk| chunk.chars().count() <= 4096));
    }

    #[test]
    fn escaped_brackets_are_plain_text() {
        let content = format!(
            "{}{}",
            "w ".repeat(2035),
            r"\[not a link really\] tail text"
        );
        let chunks = chunk_markdown_message(&content, 4096);
        assert_eq!(chunks.len(), 2);
        assert!(chunks[0].starts_with("w "));
        assert!(chunks.iter().all(|chunk| chunk.chars().count() <= 4096));
    }

    #[test]
    fn a_table_that_fits_moves_whole() {
        let rows = [
            "| **反转因子** | 上证5日-0.1% | 中性 | ★★ | 驱动证据文本 |",
            "| **情绪因子** | 涨跌比3.02 | 过热回落中 | ★★★★ | 驱动证据文本 |",
            "| **资金流因子** | 全市场净流出-95亿 | 离场 | ★★★★ | 驱动证据文本 |",
            "| **波动率因子** | 21.09% | 正常偏高 | ★★★ | 驱动证据文本 |",
            "| **动量因子** | 20日-4.53% | 中性偏弱 | ★★ | 驱动证据文本 |",
            "| **价值因子** | PE中位数39.8 | 估值偏高 | ★★★ | 驱动证据文本 |",
            "| **流动性因子** | 量比0.91 | 缩量 | ★★★ | 驱动证据文本 |",
            "| **板块因子** | 分化度7.69 | 结构性行情 | ★★★★ | 驱动证据文本 |",
        ];
        let table = format!(
            "### 4.0 因子归因\n\n| 因子 | 量化值 | 方向 | 强度 | 驱动证据 |\n|:----|:-------|:----|:----:|:--------- |\n{}\n",
            rows.join("\n")
        );
        let content = format!(
            "{}{table}\n\n### 4.1 对账\n\n{}",
            "盘前摘要。\n".repeat(50),
            "对账文本。\n".repeat(50)
        );
        let mut protected = 0;
        for max_length in (500..1000).step_by(25) {
            let chunks = chunk_markdown_message(&content, max_length);
            if chunks.len() < 2 {
                continue;
            }
            let owners: Vec<usize> = chunks
                .iter()
                .enumerate()
                .filter(|(_, chunk)| chunk.contains("| 因子 | 量化值"))
                .map(|(index, _)| index)
                .collect();
            assert_eq!(owners.len(), 1, "header split at {max_length}: {chunks:?}");
            let owner = strip_indicator(&chunks[owners[0]]);
            for row in rows {
                assert!(owner.contains(row), "row separated at {max_length}");
            }
            protected += 1;
        }
        assert!(protected >= 3);
    }

    #[test]
    fn an_oversized_table_repeats_its_header_and_keeps_rows_once() {
        let header = "| name | value |\n|:---|---:|";
        let rows: Vec<String> = (0..120)
            .map(|index| format!("| row{index} | {} |", "y".repeat(40)))
            .collect();
        let content = format!("Results:\n\n{header}\n{}", rows.join("\n"));
        let chunks = chunk_markdown_message(&content, 2000);
        assert!(chunks.len() > 2);
        assert!(chunks.iter().all(|chunk| chunk.chars().count() <= 2000));
        for chunk in &chunks {
            let body = strip_indicator(chunk);
            let lines: Vec<&str> = body.split('\n').collect();
            let first_row = lines
                .iter()
                .position(|line| line.starts_with("| row"))
                .expect("a row");
            assert_eq!(
                lines[first_row - 2..first_row].join("\n"),
                header,
                "{}",
                chunk.chars().take(120).collect::<String>()
            );
        }
        let mut seen = Vec::new();
        for chunk in &chunks {
            for line in strip_indicator(chunk).split('\n') {
                if line.starts_with("| row") {
                    seen.push(line.to_owned());
                }
            }
        }
        assert_eq!(seen, rows);

        let fenced = format!("```text\n{header}\n{}\n```", rows.join("\n"));
        let chunks = chunk_markdown_message(&fenced, 2000);
        assert_eq!(
            chunks
                .iter()
                .map(|chunk| chunk.matches("| name | value |").count())
                .sum::<usize>(),
            1
        );
    }

    #[test]
    fn a_split_never_strands_a_header_without_rows() {
        let header = "| name | value |\n|:---|---:|";
        let rows = (0..80)
            .map(|index| format!("| r{index} | {} |", "v".repeat(30)))
            .collect::<Vec<_>>()
            .join("\n");
        for pad in (0..400).step_by(3) {
            let content = format!("intro{}\n{header}\n{rows}\nend", " word".repeat(pad));
            for max_length in [300, 500, 900] {
                for chunk in chunk_markdown_message(&content, max_length) {
                    let body = strip_indicator(&chunk);
                    let last = body.trim_end().split('\n').next_back().unwrap_or("");
                    assert!(
                        !header.split('\n').any(|line| line == last),
                        "header stranded at pad {pad}, max {max_length}: {chunk}"
                    );
                }
            }
        }
    }
    fn samples() -> Vec<String> {
        let long_paras =
            ("This is a sentence that goes on for a while. ".repeat(8) + "\n\n").repeat(6);
        let fenced = format!(
            "Header line\n\n```js\n{}\n```\n\nTail paragraph after the code block ends here.",
            (0..30)
                .map(|index| format!("console.log({index}); // padding padding"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let unclosed = format!(
            "Some text before.\n\n```bash\necho one\n{}",
            "echo more stuff here to pad the line out\n".repeat(10)
        );
        let table = format!(
            "Intro paragraph.\n\n| col1 | col2 |\n|------|------|\n{}\n\nDone.",
            (0..40)
                .map(|index| format!("| value{index} | data{index} |"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        let cjk =
            "这是一个中文段落，包含了很多字符。用于测试宽字符处理。这句话结束了。\n\n".repeat(10);
        let mixed = "Start.\n\n```sql\nSELECT * FROM t;\n```\n\n| x | y |\n|---|---|\n| 1 | 2 |\n\nEnd paragraph with some extra words to pad things out.".to_owned();
        vec![
            long_paras,
            fenced,
            unclosed,
            table,
            cjk,
            mixed,
            "x".repeat(500),
        ]
    }

    #[test]
    fn paragraph_mode_respects_the_limit_unless_an_atom_is_oversized() {
        for sample in samples() {
            for limit in [80, 200, 400] {
                let chunks = split_text_fence_aware(
                    &sample,
                    limit,
                    |text| text.chars().count(),
                    true,
                    false,
                );
                let oversized_atom = split_markdown_atoms(&sample)
                    .iter()
                    .any(|atom| atom.chars().count() > limit);
                for chunk in chunks {
                    if chunk.chars().count() > limit {
                        assert!(
                            oversized_atom,
                            "chunk of {} > {limit} without an oversized atom",
                            chunk.chars().count()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn newline_mode_balances_every_chunk() {
        for sample in samples() {
            let chunks =
                split_text_fence_aware(&sample, 100, |text| text.chars().count(), false, true);
            for chunk in chunks {
                assert!(!text_has_unclosed_fence(&chunk), "{chunk}");
            }
        }
    }

    #[test]
    fn paragraph_boundary_keeps_head_plus_tail() {
        for sample in samples() {
            let (head, tail) =
                split_at_paragraph_boundary(&sample, 100, |text| text.chars().count());
            assert_eq!(format!("{head}{tail}"), sample);
            assert!(
                head.chars().count() <= 100
                    || !sample.chars().take(100).collect::<String>().contains('\n')
            );
        }
    }

    #[test]
    fn atoms_keep_a_fence_whole() {
        let atoms = split_markdown_atoms(&samples()[1]);
        let fences: Vec<&String> = atoms
            .iter()
            .filter(|atom| atom.trim_start().starts_with("```"))
            .collect();
        assert_eq!(fences.len(), 1);
        assert!(fences[0].trim_end().ends_with("```"));
    }

    #[test]
    fn streaming_fences_merge_and_separators_follow_the_boundary() {
        let chunks = vec![
            "intro\n```py\ncode line".to_owned(),
            "more code\n```\ntail".to_owned(),
        ];
        let merged = merge_streaming_fences(&chunks);
        assert_eq!(merged.len(), 1);
        assert!(!text_has_unclosed_fence(&merged[0]));
        assert_eq!(infer_block_separator("text\n```", "next"), "\n");
        assert_eq!(infer_block_separator("text", "```py\nx"), "\n");
        assert_eq!(infer_block_separator("| a | b |", "| c | d |"), "\n");
        assert_eq!(infer_block_separator("plain", "plain"), "\n\n");
    }

    #[test]
    fn greedy_packing_keeps_blocks_whole() {
        let blocks = vec!["a".repeat(40), "b".repeat(40), "c".repeat(40)];
        let packed = greedy_pack_blocks(&blocks, 100, |text| text.chars().count(), "\n\n");
        assert_eq!(packed.len(), 2);
        assert_eq!(packed[0], format!("{}\n\n{}", blocks[0], blocks[1]));
        assert_eq!(packed[1], blocks[2]);
    }
}
