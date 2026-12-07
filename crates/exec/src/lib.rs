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

/// The built-in execution backends of upstream `terminal_backends/backends.py`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendKind {
    Local,
    Docker,
    Ssh,
    Modal,
    Daytona,
    VercelSandbox,
}

impl BackendKind {
    /// Parse a backend name as upstream spells it (`TERMINAL_ENV` / `terminal.backend`).
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "local" => Self::Local,
            "docker" => Self::Docker,
            "ssh" => Self::Ssh,
            "modal" => Self::Modal,
            "daytona" => Self::Daytona,
            "vercel_sandbox" => Self::VercelSandbox,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Docker => "docker",
            Self::Ssh => "ssh",
            Self::Modal => "modal",
            Self::Daytona => "daytona",
            Self::VercelSandbox => "vercel_sandbox",
        }
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_names_round_trip() {
        for kind in [
            BackendKind::Local,
            BackendKind::Docker,
            BackendKind::Ssh,
            BackendKind::Modal,
            BackendKind::Daytona,
            BackendKind::VercelSandbox,
        ] {
            assert_eq!(BackendKind::from_name(kind.name()), Some(kind));
        }
    }

    #[test]
    fn backend_names_are_trimmed_and_case_folded() {
        assert_eq!(
            BackendKind::from_name(" Docker "),
            Some(BackendKind::Docker)
        );
        assert_eq!(
            BackendKind::from_name("VERCEL_SANDBOX"),
            Some(BackendKind::VercelSandbox)
        );
        assert_eq!(BackendKind::from_name("firecracker"), None);
    }
}
