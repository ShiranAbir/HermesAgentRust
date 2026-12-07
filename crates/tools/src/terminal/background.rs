//! Background processes of `terminal(background=true)`, held in an in-memory registry.
//!
//! Ports the behavior of upstream `terminal_backends/process_registry.py` that the
//! `process_manage` tool exposes: a rolling output buffer, status snapshots, wait, kill, and
//! pruning. Every process is its own process group, killed through the safe `rustix` API when
//! the process is killed and when the root registry is dropped (a CLI session's tool set, or
//! the gateway at shutdown). The gateway shares one root across requests and hands each
//! request a view scoped to its session, so ids are per-session. Crash recovery checkpoints, retained completed results, notifications and PTYs are gaps recorded
//! in the parity ledger.

use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tokio::sync::watch;

use super::strip_ansi;

/// Rolling output buffer, in characters (`MAX_OUTPUT_CHARS`).
pub const MAX_OUTPUT_CHARS: usize = 200_000;
/// Output tail an exit or kill snapshot carries (`COMPLETION_OUTPUT_CHARS`).
const COMPLETION_OUTPUT_CHARS: usize = 2000;
/// Finished processes stay listed this long after they started (`FINISHED_TTL_SECONDS`).
const FINISHED_TTL_SECONDS: f64 = 1800.0;
/// Tracked processes before the oldest finished one is pruned (`MAX_PROCESSES`).
pub const MAX_PROCESSES: usize = 64;
/// A prefix needs this many characters after `proc_` to resolve (`_MIN_PREFIX_CHARS`).
const MIN_PREFIX_CHARS: usize = 4;
/// Grace between SIGTERM and SIGKILL on a kill.
const KILL_GRACE: Duration = Duration::from_millis(1000);
/// How long the pipes drain after the shell exits before group members holding them are cut.
const DRAIN: Duration = Duration::from_millis(500);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64())
}

/// Redact credentials line by line, as the foreground result does.
pub(super) fn redact(text: &str) -> String {
    text.split('\n')
        .map(|line| crate::redact::file_line(line).into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

fn last_chars(text: &str, count: usize) -> &str {
    let total = text.chars().count();
    if total <= count {
        return text;
    }
    let start = text
        .char_indices()
        .nth(total - count)
        .map_or(0, |(index, _)| index);
    &text[start..]
}

#[derive(Default)]
struct Buffer {
    text: String,
    chars: usize,
}

impl Buffer {
    fn push(&mut self, chunk: &str) {
        self.text.push_str(chunk);
        self.chars += chunk.chars().count();
        if self.chars > MAX_OUTPUT_CHARS {
            let excess = self.chars - MAX_OUTPUT_CHARS;
            let cut = self
                .text
                .char_indices()
                .nth(excess)
                .map_or(self.text.len(), |(index, _)| index);
            self.text.drain(..cut);
            self.chars = MAX_OUTPUT_CHARS;
        }
    }
}

struct State {
    buffer: Buffer,
    exited: bool,
    exit_code: Option<i64>,
    reason: &'static str,
    source: &'static str,
    exited_at: f64,
    /// Set by a kill before it signals, so the exit is recorded as killed.
    kill_source: Option<&'static str>,
    /// Group members still held the pipes when the shell exited.
    orphans: bool,
}

pub struct Process {
    id: String,
    /// The conversation that started it (`owner_task_id`); empty when unowned.
    owner: String,
    command: String,
    cwd: String,
    pid: u32,
    started: Instant,
    started_at: f64,
    state: Mutex<State>,
    exit: watch::Sender<bool>,
}

impl Process {
    fn append(&self, text: &str) {
        let mut state = lock(&self.state);
        if !state.exited {
            state.buffer.push(text);
        }
    }

    /// Record an exit unless one is already recorded: the first observer's result stands.
    fn mark_exited(&self, code: i64) {
        let mut state = lock(&self.state);
        if state.exited {
            return;
        }
        let (code, reason, source) = match state.kill_source {
            Some(source) => (-15, "killed", source),
            None => (code, "exited", ""),
        };
        state.exited = true;
        state.exit_code = Some(code);
        state.reason = reason;
        state.source = source;
        state.exited_at = now();
        drop(state);
        self.exit.send_replace(true);
    }

    fn exited(&self) -> bool {
        lock(&self.state).exited
    }

    fn tail(&self, count: usize) -> String {
        strip_ansi(last_chars(&lock(&self.state).buffer.text, count))
    }

    fn head(&self) -> Value {
        let status = if self.exited() { "exited" } else { "running" };
        json!({"session_id": self.id, "command": self.command, "status": status})
    }

    fn exit_fields(&self, result: &mut Value) {
        let state = lock(&self.state);
        result["exit_code"] = json!(state.exit_code);
        result["completion_reason"] = json!(state.reason);
        result["termination_source"] = json!(state.source);
    }

    /// `_exit_snapshot`: exit metadata and the completion-sized output tail.
    fn exit_snapshot(&self, status: &str) -> Value {
        let mut result = json!({"status": status, "command": self.command});
        self.exit_fields(&mut result);
        self.completion_output(&mut result);
        result
    }

    fn completion_output(&self, result: &mut Value) {
        let chars = lock(&self.state).buffer.chars;
        result["output"] = json!(self.tail(COMPLETION_OUTPUT_CHARS));
        if chars > COMPLETION_OUTPUT_CHARS {
            result["output_cut"] = json!(chars - COMPLETION_OUTPUT_CHARS);
        }
    }

    fn uptime(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }
}

/// `_redact_process_result`: output, preview and command are masked before they leave.
fn redacted(mut result: Value) -> Value {
    for key in ["output", "output_preview"] {
        if let Some(text) = result.get(key).and_then(Value::as_str)
            && !text.is_empty()
        {
            result[key] = json!(redact(text));
        }
    }
    if let Some(text) = result.get("command").and_then(Value::as_str)
        && !text.is_empty()
    {
        result["command"] = json!(redact(text));
    }
    result
}

fn not_found(session_id: &str) -> Value {
    json!({"status": "not_found", "error": format!("No process with ID {session_id}")})
}

#[derive(Default)]
struct Inner {
    /// In start order.
    processes: Vec<Arc<Process>>,
}

/// A process registry plus the caller identity it acts for.
///
/// The root registry owns the processes: dropping it kills every group still alive. A
/// [`Registry::scoped`] view shares them but only sees, polls, waits on and kills processes its
/// owner started, as upstream's `session_action_allowed` (a caller with no identity, or a
/// process with none, is trusted). Dropping a view kills nothing.
pub struct Registry {
    inner: Arc<Mutex<Inner>>,
    owner: String,
    kill_on_drop: bool,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            inner: Arc::default(),
            owner: String::new(),
            kill_on_drop: true,
        }
    }
}

impl Registry {
    /// A view of the same processes acting for `owner` (a gateway session id).
    pub fn scoped(&self, owner: &str) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            owner: owner.to_owned(),
            kill_on_drop: false,
        }
    }

    fn allows(&self, process: &Process) -> bool {
        self.owner.is_empty() || process.owner.is_empty() || self.owner == process.owner
    }

    /// Spawn `command` in its own process group and track it.
    pub fn spawn(&self, command: &str, cwd: &Path) -> io::Result<Arc<Process>> {
        let child = spawn_child(command, cwd)?;
        let (exit, _) = watch::channel(false);
        let pid = child.id().unwrap_or(0);
        let process = Arc::new(Process {
            owner: self.owner.clone(),
            id: format!("proc_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]),
            command: command.to_owned(),
            cwd: cwd.display().to_string(),
            pid,
            started: Instant::now(),
            started_at: now(),
            state: Mutex::new(State {
                buffer: Buffer::default(),
                exited: false,
                exit_code: None,
                reason: "exited",
                source: "",
                exited_at: 0.0,
                kill_source: None,
                orphans: false,
            }),
            exit,
        });
        {
            let mut inner = lock(&self.inner);
            prune(&mut inner);
            inner.processes.push(Arc::clone(&process));
        }
        supervise(Arc::clone(&process), child);
        Ok(process)
    }

    /// Exact id, else a unique prefix (`proc_4dae` or bare `4dae`); never a guess.
    fn get(&self, session_id: &str) -> Option<Arc<Process>> {
        if session_id.is_empty() {
            return None;
        }
        let inner = lock(&self.inner);
        let visible = |p: &&Arc<Process>| self.allows(p);
        if let Some(found) = inner
            .processes
            .iter()
            .filter(visible)
            .find(|p| p.id == session_id)
        {
            return Some(Arc::clone(found));
        }
        let query = session_id.trim();
        let query = if query.starts_with("proc_") {
            query.to_owned()
        } else {
            format!("proc_{query}")
        };
        if query.chars().count() - "proc_".len() < MIN_PREFIX_CHARS {
            return None;
        }
        let mut matches = inner
            .processes
            .iter()
            .filter(visible)
            .filter(|p| p.id.starts_with(&query));
        let first = matches.next()?;
        matches.next().is_none().then(|| Arc::clone(first))
    }

    pub fn list(&self) -> Value {
        let inner = lock(&self.inner);
        // Finished entries first, then running ones, as upstream merges its two stores.
        let mine = || inner.processes.iter().filter(|p| self.allows(p));
        let ordered = mine()
            .filter(|p| p.exited())
            .chain(mine().filter(|p| !p.exited()));
        let entries: Vec<Value> = ordered
            .map(|process| {
                let state = lock(&process.state);
                let started =
                    chrono::DateTime::<chrono::Utc>::from_timestamp(process.started_at as i64, 0)
                        .map(|utc| {
                            utc.with_timezone(&chrono::Local)
                                .format("%Y-%m-%dT%H:%M:%S")
                                .to_string()
                        })
                        .unwrap_or_default();
                let mut entry = json!({
                    "session_id": process.id,
                    "command": last_chars_front(&process.command, 200),
                    "cwd": process.cwd,
                    "pid": process.pid,
                    "owner_task_id": process.owner,
                    "started_at": started,
                    "uptime_seconds": process.uptime(),
                    "status": if state.exited { "exited" } else { "running" },
                    "output_preview": last_chars(&state.buffer.text, 200),
                });
                if state.exited {
                    entry["exit_code"] = json!(state.exit_code);
                    entry["exited_at"] = json!(state.exited_at);
                    entry["completion_reason"] = json!(state.reason);
                }
                redacted(entry)
            })
            .collect();
        json!({"processes": entries})
    }

    pub fn poll(&self, session_id: &str) -> Value {
        let Some(process) = self.get(session_id) else {
            return not_found(session_id);
        };
        let mut result = process.head();
        result["pid"] = json!(process.pid);
        result["uptime_seconds"] = json!(process.uptime());
        result["output_preview"] = json!(process.tail(1000));
        if process.exited() {
            process.exit_fields(&mut result);
        }
        redacted(result)
    }

    pub fn read_log(&self, session_id: &str, offset: Option<i64>, limit: i64) -> Value {
        let Some(process) = self.get(session_id) else {
            return not_found(session_id);
        };
        let full = strip_ansi(&lock(&process.state).buffer.text);
        let lines: Vec<&str> = full.lines().collect();
        let total = lines.len();
        let selected: &[&str] = if offset.is_none() && limit > 0 {
            &lines[total.saturating_sub(usize::try_from(limit).unwrap_or(usize::MAX))..]
        } else {
            let start = offset.unwrap_or(0);
            let (from, to) = slice_bounds(total, start, start.saturating_add(limit));
            &lines[from..to]
        };
        let mut result = process.head();
        result["output"] = json!(selected.join("\n"));
        result["total_lines"] = json!(total);
        result["showing"] = json!(format!("{} lines", selected.len()));
        redacted(result)
    }

    pub async fn wait(&self, session_id: &str, timeout: Option<i64>) -> Value {
        let max_timeout = max_wait_timeout();
        if let Some(requested) = timeout
            && requested <= 0
        {
            return json!({"status": "error", "error": format!("timeout must be positive (got {requested})")});
        }
        let mut timeout_note = None;
        let mut effective = timeout.unwrap_or(max_timeout);
        if let Some(requested) = timeout
            && requested > max_timeout
        {
            effective = max_timeout;
            timeout_note = Some(format!(
                "Requested wait of {requested}s was clamped to configured limit of {max_timeout}s"
            ));
        }
        let Some(process) = self.get(session_id) else {
            return not_found(session_id);
        };
        let mut exit = process.exit.subscribe();
        let window = Duration::from_secs(u64::try_from(effective).unwrap_or(0));
        let exited = tokio::time::timeout(window, exit.wait_for(|exited| *exited))
            .await
            .is_ok();
        if exited {
            let mut result = process.exit_snapshot("exited");
            if let Some(note) = timeout_note {
                result["timeout_note"] = json!(note);
            }
            return redacted(result);
        }
        let mut base = format!(
            "Wait window of {effective}s elapsed — the process is still running. This is not an error. Uptime: {}s.",
            process.uptime()
        );
        base.push_str(
            " Poll again later or use terminal(background=true, notify_on_complete=true) next time for automatic notification.",
        );
        let note = match timeout_note {
            Some(prefix) => format!("{prefix}. {base}"),
            None => base,
        };
        redacted(json!({
            "status": "timeout",
            "command": process.command,
            "output": process.tail(1000),
            "process_running": true,
            "timeout_note": note,
        }))
    }

    pub async fn kill(&self, session_id: &str) -> Value {
        let Some(process) = self.get(session_id) else {
            return not_found(session_id);
        };
        redacted(kill_process(&process, "process.kill").await)
    }

    /// Stdin actions: a background process runs with stdin on `/dev/null`, as upstream's pipe
    /// mode does, and this port has no PTY to relaunch it with.
    pub fn stdin(&self, session_id: &str) -> Value {
        let Some(process) = self.get(session_id) else {
            return not_found(session_id);
        };
        let reason = "this port has no PTY support";
        if process.exited() {
            return json!({"status": "already_exited", "error": format!(
                "Process has already finished. It ran without stdin ({reason}), so if it read stdin, it got end-of-file at once. {NON_INTERACTIVE}"
            )});
        }
        json!({"status": "error", "error": format!(
            "This process has no stdin: {reason}. Relaunching with pty=true would not help. {NON_INTERACTIVE}"
        )})
    }

    /// Kill every process group still alive. Also run when the registry is dropped.
    pub fn kill_all(&self) {
        for process in lock(&self.inner).processes.iter() {
            let state = lock(&process.state);
            if !state.exited || state.orphans {
                kill_group(process.pid, Signal::Kill);
            }
        }
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        if self.kill_on_drop {
            self.kill_all();
        }
    }
}

const NON_INTERACTIVE: &str =
    "Pass input non-interactively instead (arguments, a here-doc, or `printf ... | cmd`).";

fn last_chars_front(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

fn max_wait_timeout() -> i64 {
    std::env::var("TERMINAL_TIMEOUT")
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(180)
}

/// Python slice bounds `[start:stop]` over `len` items.
fn slice_bounds(len: usize, start: i64, stop: i64) -> (usize, usize) {
    let len_i = i64::try_from(len).unwrap_or(i64::MAX);
    let norm = |value: i64| {
        let value = if value < 0 {
            value.saturating_add(len_i)
        } else {
            value
        };
        usize::try_from(value.clamp(0, len_i)).unwrap_or(len)
    };
    let (from, to) = (norm(start), norm(stop));
    (from, to.max(from))
}

/// Drop expired finished entries, then the oldest finished one over the cap (`_prune_if_needed`).
fn prune(inner: &mut Inner) {
    let current = now();
    let expired: Vec<String> = inner
        .processes
        .iter()
        .filter(|p| p.exited() && current - p.started_at > FINISHED_TTL_SECONDS)
        .map(|p| p.id.clone())
        .collect();
    let mut remove = expired.clone();
    if inner.processes.len() - expired.len() >= MAX_PROCESSES
        && let Some(oldest) = inner
            .processes
            .iter()
            .filter(|p| p.exited() && !expired.contains(&p.id))
            .min_by(|a, b| a.started_at.total_cmp(&b.started_at))
    {
        remove.push(oldest.id.clone());
    }
    inner.processes.retain(|p| !remove.contains(&p.id));
}

async fn kill_process(process: &Arc<Process>, source: &'static str) -> Value {
    if process.exited() {
        kill_orphans(process);
        return process.exit_snapshot("already_exited");
    }
    lock(&process.state).kill_source = Some(source);
    kill_group(process.pid, Signal::Term);
    let mut exit = process.exit.subscribe();
    if tokio::time::timeout(KILL_GRACE, exit.wait_for(|exited| *exited))
        .await
        .is_err()
    {
        kill_group(process.pid, Signal::Kill);
        if tokio::time::timeout(Duration::from_secs(2), exit.wait_for(|exited| *exited))
            .await
            .is_err()
        {
            return json!({
                "status": "error",
                "error": "Kill incomplete: 1 process(es) still alive; session running",
                "session_id": process.id,
                "process_running": true,
            });
        }
    }
    kill_orphans(process);
    let mut result = json!({
        "status": "killed",
        "session_id": process.id,
        "completion_reason": "killed",
        "termination_source": source,
    });
    process.completion_output(&mut result);
    result
}

/// Cut group members that kept the pipes after the shell exited.
fn kill_orphans(process: &Process) {
    if lock(&process.state).orphans {
        kill_group(process.pid, Signal::Kill);
    }
}

#[derive(Clone, Copy)]
enum Signal {
    Term,
    Kill,
}

#[cfg(unix)]
fn kill_group(pid: u32, signal: Signal) {
    if let Some(pid) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        let signal = match signal {
            Signal::Term => rustix::process::Signal::TERM,
            Signal::Kill => rustix::process::Signal::KILL,
        };
        let _ = rustix::process::kill_process_group(pid, signal);
    }
}

#[cfg(not(unix))]
fn kill_group(_pid: u32, _signal: Signal) {}

#[cfg(not(unix))]
fn spawn_child(_command: &str, _cwd: &Path) -> io::Result<tokio::process::Child> {
    Err(io::Error::other(
        "the terminal tool is only supported on Unix platforms in this port",
    ))
}

#[cfg(unix)]
fn spawn_child(command: &str, cwd: &Path) -> io::Result<tokio::process::Child> {
    use std::process::Stdio;
    let shell = if Path::new("/bin/bash").exists() {
        "/bin/bash"
    } else {
        "/bin/sh"
    };
    tokio::process::Command::new(shell)
        .arg("-c")
        .arg(command)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
}

/// Read the pipes into the rolling buffer and record the exit once the shell is gone and the
/// pipes drained.
fn supervise(process: Arc<Process>, mut child: tokio::process::Child) {
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(tokio::spawn(read(stdout, Arc::clone(&process))));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(tokio::spawn(read(stderr, Arc::clone(&process))));
    }
    tokio::spawn(async move {
        let code = match child.wait().await {
            Ok(status) => exit_code(status),
            Err(_) => -1,
        };
        let drained = tokio::time::timeout(DRAIN, async {
            for reader in &mut readers {
                let _ = reader.await;
            }
        })
        .await;
        if drained.is_err() {
            lock(&process.state).orphans = true;
            for reader in &readers {
                reader.abort();
            }
        }
        process.mark_exited(code);
    });
}

#[cfg(unix)]
fn exit_code(status: std::process::ExitStatus) -> i64 {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .map(i64::from)
        .or_else(|| status.signal().map(|signal| -i64::from(signal)))
        .unwrap_or(-1)
}

#[cfg(not(unix))]
fn exit_code(status: std::process::ExitStatus) -> i64 {
    status.code().map_or(-1, i64::from)
}

async fn read<R: tokio::io::AsyncRead + Unpin>(mut stream: R, process: Arc<Process>) {
    use tokio::io::AsyncReadExt;
    let mut buffer = vec![0u8; 4096];
    let mut pending: Vec<u8> = Vec::new();
    loop {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                let text = decode(&mut pending, &buffer[..count]);
                if !text.is_empty() {
                    process.append(&text);
                }
            }
        }
    }
    if !pending.is_empty() {
        process.append(&String::from_utf8_lossy(&pending));
    }
}

/// Incremental UTF-8 decode: a multibyte character split across reads is held until complete.
fn decode(pending: &mut Vec<u8>, chunk: &[u8]) -> String {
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn cwd() -> std::path::PathBuf {
        std::env::temp_dir()
    }

    async fn until_exited(process: &Process) {
        let mut exit = process.exit.subscribe();
        tokio::time::timeout(Duration::from_secs(10), exit.wait_for(|e| *e))
            .await
            .expect("process exits")
            .unwrap();
    }

    #[tokio::test]
    async fn start_poll_and_exit() {
        let registry = Registry::default();
        let process = registry.spawn("echo hello; exit 3", &cwd()).unwrap();
        assert!(process.id().starts_with("proc_"));
        until_exited(&process).await;
        let poll = registry.poll(process.id());
        assert_eq!(poll["status"], "exited");
        assert_eq!(poll["exit_code"], 3);
        assert_eq!(poll["completion_reason"], "exited");
        assert_eq!(poll["output_preview"], "hello\n");
        // A unique prefix resolves; bare hex works too.
        let bare = &process.id()["proc_".len().."proc_".len() + 5];
        assert_eq!(registry.poll(bare)["session_id"], process.id());
        assert_eq!(registry.poll("proc_zzzz")["status"], "not_found");
        assert_eq!(registry.poll("nope")["error"], "No process with ID nope");
        let log = registry.read_log(process.id(), None, 200);
        assert_eq!(log["total_lines"], 1);
        assert_eq!(log["showing"], "1 lines");
    }

    #[tokio::test]
    async fn kill_takes_the_whole_group() {
        let registry = Registry::default();
        let process = registry
            .spawn("sleep 300 & echo $! ; wait", &cwd())
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let child: i32 = registry.poll(process.id())["output_preview"]
            .as_str()
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let killed = registry.kill(process.id()).await;
        assert_eq!(killed["status"], "killed");
        assert_eq!(killed["completion_reason"], "killed");
        assert_eq!(killed["termination_source"], "process.kill");
        let again = registry.kill(process.id()).await;
        assert_eq!(again["status"], "already_exited");
        assert_eq!(registry.poll(process.id())["exit_code"], -15);
        tokio::time::sleep(Duration::from_millis(200)).await;
        let status = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &child.to_string()])
            .output()
            .unwrap();
        // Minimal container init processes can leave dead descendants unreaped.
        let state = String::from_utf8_lossy(&status.stdout);
        assert!(
            state.trim().is_empty() || state.trim_start().starts_with('Z'),
            "grandchild is still running: {state}"
        );
    }

    #[tokio::test]
    async fn wait_times_out_then_sees_exit() {
        let registry = Registry::default();
        let process = registry.spawn("sleep 1; echo done", &cwd()).unwrap();
        let waited = registry.wait(process.id(), Some(1)).await;
        // Either window may win the race with a 1s sleep; the timeout shape is checked below.
        if waited["status"] == "timeout" {
            assert_eq!(waited["process_running"], true);
            let note = waited["timeout_note"].as_str().unwrap();
            assert!(note.starts_with("Wait window of 1s elapsed"), "{note}");
        }
        let waited = registry.wait(process.id(), Some(10)).await;
        assert_eq!(waited["status"], "exited");
        assert_eq!(waited["output"], "done\n");
        assert_eq!(
            registry.wait(process.id(), Some(0)).await["error"],
            "timeout must be positive (got 0)"
        );
        let slow = registry.spawn("sleep 300", &cwd()).unwrap();
        let waited = registry.wait(slow.id(), Some(1)).await;
        assert_eq!(waited["status"], "timeout");
        assert_eq!(waited["process_running"], true);
        assert!(
            waited["timeout_note"]
                .as_str()
                .unwrap()
                .starts_with("Wait window of 1s elapsed — the process is still running.")
        );
    }

    #[tokio::test]
    async fn output_is_capped_to_the_rolling_tail() {
        let registry = Registry::default();
        let process = registry
            .spawn("head -c 300000 /dev/zero | tr '\\0' a; echo END", &cwd())
            .unwrap();
        until_exited(&process).await;
        assert_eq!(lock(&process.state).buffer.chars, MAX_OUTPUT_CHARS);
        let waited = registry.wait(process.id(), Some(5)).await;
        assert_eq!(waited["output"].as_str().unwrap().chars().count(), 2000);
        assert_eq!(waited["output_cut"], MAX_OUTPUT_CHARS - 2000);
        assert!(waited["output"].as_str().unwrap().ends_with("aaaEND\n"));
    }

    #[tokio::test]
    async fn scoped_views_share_processes_but_only_see_their_own() {
        let root = Registry::default();
        let alice = root.scoped("alice");
        let bob = root.scoped("bob");
        let process = alice.spawn("sleep 30", &cwd()).unwrap();
        assert_eq!(alice.poll(process.id())["status"], "running");
        assert_eq!(bob.poll(process.id())["status"], "not_found");
        assert_eq!(bob.kill(process.id()).await["status"], "not_found");
        assert_eq!(bob.list()["processes"], json!([]));
        assert_eq!(alice.list()["processes"][0]["owner_task_id"], "alice");
        // An identity-free caller is trusted, as upstream's internal plumbing is.
        assert_eq!(root.poll(process.id())["status"], "running");
        // Dropping a view kills nothing; the root does.
        drop(alice);
        assert!(!process.exited());
        drop(root);
        until_exited(&process).await;
    }

    #[tokio::test]
    async fn dropping_the_registry_kills_running_groups() {
        let registry = Registry::default();
        let process = registry.spawn("sleep 300", &cwd()).unwrap();
        let pid = rustix::process::Pid::from_raw(i32::try_from(process.pid()).unwrap()).unwrap();
        assert!(rustix::process::test_kill_process(pid).is_ok());
        drop(registry);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(rustix::process::test_kill_process(pid).is_err());
    }

    #[tokio::test]
    async fn prunes_oldest_finished_over_the_cap() {
        let registry = Registry::default();
        let mut first = String::new();
        for index in 0..=MAX_PROCESSES {
            let process = registry.spawn("true", &cwd()).unwrap();
            until_exited(&process).await;
            if index == 0 {
                first = process.id().to_owned();
            }
        }
        assert!(lock(&registry.inner).processes.len() <= MAX_PROCESSES);
        assert_eq!(registry.poll(&first)["status"], "not_found");
    }

    #[test]
    fn decoder_holds_split_characters() {
        let mut pending = Vec::new();
        let bytes = "é".as_bytes();
        assert_eq!(decode(&mut pending, &bytes[..1]), "");
        assert_eq!(decode(&mut pending, &bytes[1..]), "é");
        assert_eq!(decode(&mut pending, &[0xff, b'a']), "\u{fffd}a");
    }

    #[test]
    fn slices_like_python() {
        assert_eq!(slice_bounds(10, 2, 5), (2, 5));
        assert_eq!(slice_bounds(10, -3, 100), (7, 10));
        assert_eq!(slice_bounds(10, 8, 3), (8, 8));
    }
}
