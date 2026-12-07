//! Output capture shared by every backend: the bounded head/tail collector of foreground
//! runs, incremental UTF-8 decoding, and ANSI stripping.

use std::sync::LazyLock;

const HEAD_BYTES: usize = 80_000;
const TAIL_BYTES: usize = 120_000;

/// Keeps the first `HEAD_BYTES` and last `TAIL_BYTES` of a stream.
#[derive(Default)]
pub struct Collector {
    head: Vec<u8>,
    tail: Vec<u8>,
    total: usize,
}

impl Collector {
    pub fn push(&mut self, chunk: &[u8]) {
        self.total += chunk.len();
        let room = HEAD_BYTES.saturating_sub(self.head.len());
        let (head, rest) = chunk.split_at(room.min(chunk.len()));
        self.head.extend_from_slice(head);
        self.tail.extend_from_slice(rest);
        if self.tail.len() > TAIL_BYTES {
            let excess = self.tail.len() - TAIL_BYTES;
            self.tail.drain(..excess);
        }
    }

    /// The captured text plus `suffix`, and the characters dropped between head and tail.
    pub fn render(&self, suffix: &str) -> (String, usize) {
        let kept = self.head.len() + self.tail.len();
        // Bytes stand in for characters across the gap.
        let dropped_chars = self.total - kept;
        let mut text = String::from_utf8_lossy(&self.head).into_owned();
        text.push_str(&String::from_utf8_lossy(&self.tail));
        text.push_str(suffix);
        (text, dropped_chars)
    }
}

/// Incremental UTF-8 decode: a multibyte character split across reads is held until complete.
pub fn decode(pending: &mut Vec<u8>, chunk: &[u8]) -> String {
    pending.extend_from_slice(chunk);
    let mut out = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(text) => {
                out.push_str(text);
                pending.clear();
                return out;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                out.push_str(&String::from_utf8_lossy(&pending[..valid]));
                match error.error_len() {
                    None => {
                        pending.drain(..valid);
                        return out;
                    }
                    Some(bad) => {
                        out.push('\u{fffd}');
                        pending.drain(..valid + bad);
                    }
                }
            }
        }
    }
}

pub fn strip_ansi(text: &str) -> String {
    static ANSI: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-Z\\-_]",
        )
        .expect("ansi pattern")
    });
    ANSI.replace_all(text, "").into_owned()
}
