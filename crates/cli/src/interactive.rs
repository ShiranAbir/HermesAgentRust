//! Line-oriented interactive `hermes chat` (no `-q`).
//!
//! This is not upstream's prompt_toolkit TUI: it reads one user turn per stdin
//! line until EOF or `/exit`, keeps a single session across turns, and asks for
//! tool approval with the classic CLI's plain `input()` prompt
//! (`approval/prompt.py::_ask_human`, strings from `locales/en.yaml`).

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use async_trait::async_trait;
use hermes_contracts::{Message, SessionId, ToolCall};
use hermes_runtime::approval::{
    ApprovalPrompt, ApprovalRequest, ApprovalScope, PromptChoice, SessionApprovals,
};
use hermes_runtime::compaction::CompactionPolicy;
use hermes_runtime::{AdapterError, ApprovalDecision, Session, ToolDispatcher, ToolPreparation};
use hermes_sqlite::{SqliteApprovalGrants, SqliteSession};
use tokio::sync::{Mutex, mpsc};

use crate::model::ChatModel;
use crate::tools::Tools;

/// Human waits do not count against the turn deadline upstream; this port has no
/// pause for them, so an interactive turn gets a deadline no approval can reach.
const TURN_TIMEOUT: Duration = Duration::from_secs(3600);

/// Lines read from stdin by a detached thread, so a prompt that times out can
/// be dropped without a blocked read swallowing the next line.
type Lines = Arc<Mutex<mpsc::UnboundedReceiver<String>>>;

fn spawn_reader() -> Lines {
    let (sender, receiver) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        loop {
            let mut line = String::new();
            match input.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if sender.send(line).is_err() {
                        break;
                    }
                }
            }
        }
    });
    Arc::new(Mutex::new(receiver))
}

struct StdinPrompt {
    lines: Lines,
}

/// Upstream `_CLI_CHOICE_ALIASES` plus the once-only menu's `o,once` / `d,deny`.
fn parse_choice(input: &str, allow_session: bool, allow_permanent: bool) -> PromptChoice {
    let input = input.trim().to_lowercase();
    if !allow_session {
        return match input.as_str() {
            "o" | "once" => PromptChoice::Once,
            _ => PromptChoice::Deny,
        };
    }
    match input.as_str() {
        "o" | "once" => PromptChoice::Once,
        "s" | "session" => PromptChoice::Session,
        "a" | "always" if allow_permanent => PromptChoice::Always,
        "a" | "always" => PromptChoice::Session,
        _ => PromptChoice::Deny,
    }
}

#[async_trait]
impl ApprovalPrompt for StdinPrompt {
    async fn ask(&self, _session: &SessionId, request: &ApprovalRequest<'_>) -> PromptChoice {
        let (allow_session, allow_permanent) = match request.scope {
            ApprovalScope::Once => (false, false),
            ApprovalScope::Session(_) => (true, false),
            ApprovalScope::Permanent(_) => (true, true),
        };
        let (menu, prompt) = match (allow_session, allow_permanent) {
            (false, _) => ("      [o]nce  |  [d]eny", "      Choice [o/D]: "),
            (true, true) => (
                "      [o]nce  |  [s]ession  |  [a]lways  |  [d]eny",
                "      Choice [o/s/a/D]: ",
            ),
            (true, false) => (
                "      [o]nce  |  [s]ession  |  [d]eny",
                "      Choice [o/s/D]: ",
            ),
        };
        {
            let mut stdout = io::stdout().lock();
            let _ = write!(
                stdout,
                "\n  \u{26a0}\u{fe0f}  DANGEROUS COMMAND: {}\n\n{menu}\n\n{prompt}",
                request.description
            );
            let _ = stdout.flush();
        }
        let line = self.lines.lock().await.recv().await;
        let mut stdout = io::stdout().lock();
        let Some(line) = line else {
            // EOF: nobody can answer, which upstream reports as a cancelled prompt.
            let _ = writeln!(stdout, "\n      \u{2717} Cancelled\n");
            return PromptChoice::Unavailable;
        };
        let choice = parse_choice(&line, allow_session, allow_permanent);
        let _ = writeln!(
            stdout,
            "{}\n",
            match choice {
                PromptChoice::Once => "      \u{2713} Allowed once",
                PromptChoice::Session => "      \u{2713} Allowed for this session",
                PromptChoice::Always => "      \u{2713} Added to permanent allowlist",
                _ => "      \u{2717} Denied",
            }
        );
        choice
    }
}

/// `format_approval_window`: 300 is "5 minutes", 90 is "90 seconds".
fn window(seconds: u64) -> String {
    let (count, unit) = if seconds != 0 && seconds.is_multiple_of(3600) {
        (seconds / 3600, "hour")
    } else if seconds != 0 && seconds.is_multiple_of(60) {
        (seconds / 60, "minute")
    } else {
        (seconds, "second")
    };
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

fn timeout_notice(timeout: Duration) -> String {
    let seconds = timeout.as_secs();
    format!(
        "\n      \u{23f1} No answer in {} \u{2014} the command was not run. Ask again to retry, or raise the limit: hermes config set approvals.timeout {}\n",
        window(seconds),
        seconds * 3
    )
}

/// Routes approval-gated calls to the stdin prompt, as the gateway wrapper does
/// for its SSE prompt.
struct InteractiveTools {
    inner: Tools,
    approvals: SessionApprovals<'static>,
    prompt: StdinPrompt,
    timeout: Duration,
}

#[async_trait]
impl ToolDispatcher for InteractiveTools {
    fn prepare(&self, call: &ToolCall) -> Result<ToolPreparation, AdapterError> {
        self.inner.prepare(call)
    }

    async fn approve_external(&self, session: &SessionId, call: &ToolCall) -> ApprovalDecision {
        let decision = self.decide(session, call).await;
        if matches!(decision, ApprovalDecision::TimedOut) {
            let mut stdout = io::stdout().lock();
            let _ = writeln!(stdout, "{}", timeout_notice(self.timeout));
            let _ = stdout.flush();
        }
        decision
    }

    fn rebuild_system_prompt(&self) -> Option<String> {
        self.inner.rebuild_system_prompt()
    }

    async fn invoke(&self, call: &ToolCall, history: &[Message]) -> Result<String, AdapterError> {
        self.inner.invoke(call, history).await
    }
}

impl InteractiveTools {
    async fn decide(&self, session: &SessionId, call: &ToolCall) -> ApprovalDecision {
        if self.inner.is_terminal(call) {
            let prompt = Some((&self.approvals, &self.prompt as &dyn ApprovalPrompt));
            return self.inner.approve_terminal(session, call, prompt).await;
        }
        if self.inner.is_ungated_write(call) {
            return ApprovalDecision::Approved;
        }
        let Some(profile) = self.inner.profile_for_approval(call) else {
            return ApprovalDecision::Unavailable;
        };
        // Upstream checks yolo and `approvals.mode: off` before it prompts anyone.
        if crate::write_file::bypasses_prompt(profile).await {
            return ApprovalDecision::Approved;
        }
        let Some(request) = self.inner.external_request(call) else {
            return ApprovalDecision::Unavailable;
        };
        let question = ApprovalRequest {
            tool_name: &request.tool,
            description: &request.description,
            scope: ApprovalScope::Permanent(&request.rule),
        };
        self.approvals
            .decide(session, &question, Some(&self.prompt))
            .await
    }
}

pub struct Setup {
    pub root: PathBuf,
    pub session: SqliteSession,
    pub model: ChatModel,
    pub tools: Tools,
    pub max_model_calls: usize,
    pub compaction: Option<CompactionPolicy>,
    pub json: bool,
}

enum Command {
    Exit,
    Unsupported(String),
}

/// Classic CLI slash commands. Only the exit aliases are ported.
fn command(line: &str) -> Option<Command> {
    let rest = line.strip_prefix('/')?;
    let name = rest.split_whitespace().next()?.to_lowercase();
    // A path such as `/tmp/x` is a message, not a command.
    if name.contains('/') {
        return None;
    }
    Some(match name.as_str() {
        "quit" | "exit" if rest.split_whitespace().count() == 1 => Command::Exit,
        _ => Command::Unsupported(name),
    })
}

pub async fn run(setup: Setup) -> Result<()> {
    let Setup {
        root,
        mut session,
        mut model,
        tools,
        max_model_calls,
        compaction,
        json,
    } = setup;
    let timeout = crate::write_file::prompt_timeout(root.clone()).await;
    let grants = SqliteApprovalGrants::open(root)
        .await
        .map_err(anyhow::Error::from_boxed)
        .context("open profile approval store")?;
    let lines = spawn_reader();
    let tools = InteractiveTools {
        inner: tools,
        approvals: SessionApprovals::with_shared_grants(
            session.id().clone(),
            timeout,
            Arc::new(grants),
        ),
        prompt: StdinPrompt {
            lines: Arc::clone(&lines),
        },
        timeout,
    };
    let tty = io::stdin().is_terminal();
    loop {
        if tty {
            eprint!("> ");
            let _ = io::stderr().flush();
        }
        let Some(line) = lines.lock().await.recv().await else {
            break;
        };
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        match command(text) {
            Some(Command::Exit) => break,
            Some(Command::Unsupported(name)) => {
                eprintln!(
                    "/{} is not supported by this port yet.",
                    name.escape_debug()
                );
                continue;
            }
            None => {}
        }
        let result = crate::run_one_turn(
            &mut session,
            &mut model,
            &tools,
            hermes_runtime::TurnInput::New(text.to_owned()),
            max_model_calls,
            TURN_TIMEOUT,
            compaction.clone(),
            json,
        )
        .await;
        if let Err(error) = result {
            eprintln!("Error: {error:#}");
        }
    }
    Ok(())
}
