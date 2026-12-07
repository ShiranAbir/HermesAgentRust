//! Execution backends for the terminal tool.
//!
//! Ports the split of upstream `terminal_backends/`: a backend contract the terminal tool
//! talks to, and the built-in backends behind it. Only the local backend exists in this
//! port so far; Docker, SSH, Modal, Daytona and Vercel Sandbox remain recorded gaps.

use std::io;
use std::path::Path;

use async_trait::async_trait;

pub use crate::local::LocalBackend;

mod local;

/// The result of one foreground command on any backend.
pub struct RawOutcome {
    pub output: String,
    pub exit_code: i64,
    /// Characters the bounded capture dropped between head and tail.
    pub dropped_chars: usize,
}

/// One execution environment: spawn a command, capture its bounded output, and report the
/// exit code. Mirrors the `execute()` contract of upstream `terminal_backends/environment.py`.
#[async_trait]
pub trait TerminalBackend: Send + Sync {
    /// The backend name reported by `hermes dump` and requirement checks.
    fn name(&self) -> &'static str;

    /// Run one foreground command in `cwd` and kill its process group on timeout.
    async fn execute(&self, command: &str, cwd: &Path, timeout: u64) -> io::Result<RawOutcome>;
}
