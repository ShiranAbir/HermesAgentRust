//! Foreground process execution: one process group per command, killed on timeout,
//! cancellation, or when a pipe holder outlives the shell.

#[cfg(not(unix))]
use std::io;
#[cfg(not(unix))]
use std::path::Path;

pub struct RawOutcome {
    pub output: String,
    pub exit_code: i64,
    /// Characters the bounded capture dropped between head and tail.
    pub dropped_chars: usize,
}

#[cfg(not(unix))]
pub async fn run(_command: &str, _cwd: &Path, _timeout: u64) -> io::Result<RawOutcome> {
    Err(io::Error::other(
        "the terminal tool is only supported on Unix platforms in this port",
    ))
}

#[cfg(unix)]
pub use unix::run;

#[cfg(unix)]
mod unix {
    use std::io;
    use std::os::unix::process::ExitStatusExt;
    use std::path::Path;
    use std::process::Stdio;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tokio::io::AsyncReadExt;
    use tokio::process::Command;

    use super::RawOutcome;

    const HEAD_BYTES: usize = 80_000;
    const TAIL_BYTES: usize = 120_000;

    #[derive(Default)]
    struct Collector {
        head: Vec<u8>,
        tail: Vec<u8>,
        total: usize,
    }

    impl Collector {
        fn push(&mut self, chunk: &[u8]) {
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

        fn render(&self, suffix: &str) -> (String, usize) {
            let kept = self.head.len() + self.tail.len();
            let dropped = self.total - kept;
            let mut text = String::from_utf8_lossy(&self.head).into_owned();
            let dropped_chars = if dropped > 0 {
                // Bytes stand in for characters across the gap.
                dropped
            } else {
                0
            };
            text.push_str(&String::from_utf8_lossy(&self.tail));
            text.push_str(suffix);
            (text, dropped_chars)
        }
    }

    /// Kills the whole process group when dropped, so a cancelled call leaves no children.
    struct GroupKill(Option<u32>);

    impl GroupKill {
        fn kill(&self) {
            if let Some(pid) = self.0
                && let Some(pid) = i32::try_from(pid)
                    .ok()
                    .and_then(rustix::process::Pid::from_raw)
            {
                let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
            }
        }
    }

    impl Drop for GroupKill {
        fn drop(&mut self) {
            self.kill();
        }
    }

    fn shell() -> &'static str {
        if Path::new("/bin/bash").exists() {
            "/bin/bash"
        } else {
            "/bin/sh"
        }
    }

    pub async fn run(command: &str, cwd: &Path, timeout: u64) -> io::Result<RawOutcome> {
        let mut child = Command::new(shell())
            .arg("-c")
            .arg(command)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()?;
        let group = GroupKill(child.id());
        let collector = Arc::new(Mutex::new(Collector::default()));
        let mut readers = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            readers.push(tokio::spawn(read(stdout, Arc::clone(&collector))));
        }
        if let Some(stderr) = child.stderr.take() {
            readers.push(tokio::spawn(read(stderr, Arc::clone(&collector))));
        }
        let waited = tokio::time::timeout(Duration::from_secs(timeout), child.wait()).await;
        let (exit_code, suffix) = match waited {
            Ok(status) => {
                let status = status?;
                let code = status
                    .code()
                    .map(i64::from)
                    .or_else(|| status.signal().map(|signal| -i64::from(signal)))
                    .unwrap_or(-1);
                (code, String::new())
            }
            Err(_) => {
                group.kill();
                let _ = child.wait().await;
                (124, format!("\n[Command timed out after {timeout}s]"))
            }
        };
        // The shell exited; let the pipes drain, then kill any group member still holding them.
        let drained = tokio::time::timeout(Duration::from_millis(500), async {
            for reader in &mut readers {
                let _ = reader.await;
            }
        })
        .await;
        if drained.is_err() {
            group.kill();
            tokio::time::sleep(Duration::from_millis(50)).await;
            for reader in &readers {
                reader.abort();
            }
        }
        let (output, dropped_chars) = collector
            .lock()
            .map_err(|_| io::Error::other("output collector poisoned"))?
            .render(&suffix);
        // Leave a clean group behind only when pipes closed normally: the group id may be reused.
        let mut group = group;
        if drained.is_ok() {
            group.0 = None;
        }
        Ok(RawOutcome {
            output,
            exit_code,
            dropped_chars,
        })
    }

    async fn read<R: tokio::io::AsyncRead + Unpin>(
        mut stream: R,
        collector: Arc<Mutex<Collector>>,
    ) {
        let mut buffer = vec![0u8; 8192];
        loop {
            match stream.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    if let Ok(mut collector) = collector.lock() {
                        collector.push(&buffer[..count]);
                    }
                }
            }
        }
    }
}
