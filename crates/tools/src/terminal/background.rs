//! Background processes of `terminal(background=true)`.
//!
//! The registry itself lives in `hermes-exec`; this wrapper supplies the tool-side policy it
//! must not own: credential redaction of everything that leaves it.

use std::ops::Deref;

pub use hermes_exec::{MAX_OUTPUT_CHARS, MAX_PROCESSES, Process};

/// Redact credentials line by line, as the foreground result does.
pub(super) fn redact(text: &str) -> String {
    text.split('\n')
        .map(|line| crate::redact::file_line(line).into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A `hermes-exec` process registry whose results are redacted.
pub struct Registry(hermes_exec::Registry);

impl Default for Registry {
    fn default() -> Self {
        Self(hermes_exec::Registry::with_redactor(redact))
    }
}

impl Registry {
    /// A view of the same processes acting for `owner` (a gateway session id).
    pub fn scoped(&self, owner: &str) -> Self {
        Self(self.0.scoped(owner))
    }
}

impl Deref for Registry {
    type Target = hermes_exec::Registry;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
