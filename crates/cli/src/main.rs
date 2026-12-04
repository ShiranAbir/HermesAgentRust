#![forbid(unsafe_code)]

mod directory;
mod fixture;
mod model;
mod patch;
mod profiles;
mod read_file;
mod redact;
mod search_files;
mod todo;
mod tools;
mod workspace;
mod write_file;

use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use fixture::FixtureModel;
use hermes_config::approval::ApprovalPolicy;
use hermes_config::model::ModelConfig;
use hermes_contracts::{SessionId, TurnEvent};
use hermes_runtime::{Session, TurnInput, TurnLimits, run_turn};
use hermes_sqlite::{SqliteApprovalGrants, SqliteSession};
use model::{ChatModel, Completions, Messages, Responses};
use profiles::Profiles;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tools::{Tools, Toolset};
use workspace::Workspace;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[arg(long, env = "HERMES_RUST_HOME", global = true)]
    state_dir: Option<PathBuf>,
    #[arg(short, long, global = true)]
    profile: Option<String>,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Run a model turn.
    Chat {
        #[arg(short, long, required_unless_present = "retry")]
        query: Option<String>,
        /// Retry the last unanswered input in the resumed session.
        #[arg(long, requires = "resume", conflicts_with = "query")]
        retry: bool,
        #[arg(short, long)]
        resume: Option<SessionId>,
        #[arg(long, conflicts_with_all = ["model", "base_url", "api_mode", "stream", "fixture_tools"])]
        fixture: Option<PathBuf>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        base_url: Option<String>,
        #[arg(long, value_enum)]
        api_mode: Option<ApiMode>,
        #[arg(long)]
        stream: bool,
        #[arg(long)]
        fixture_tools: bool,
        /// Enable a native toolset.
        #[arg(long = "toolset", value_enum)]
        toolsets: Vec<Toolset>,
        /// Directory the native file toolset is allowed to read.
        #[arg(long, requires = "toolsets")]
        workspace: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Inspect a Rust session transcript as JSON.
    Transcript { session: SessionId },
    /// Inspect approval settings or revoke permanent approvals for a Rust profile.
    Approvals {
        #[command(subcommand)]
        action: ApprovalAction,
    },
    /// Create, list, or select an isolated Rust profile.
    Profile {
        #[command(subcommand)]
        action: ProfileAction,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum ApiMode {
    #[value(name = "chat_completions")]
    ChatCompletions,
    #[value(name = "anthropic_messages")]
    AnthropicMessages,
    #[value(name = "codex_responses")]
    CodexResponses,
}

impl ApiMode {
    fn configured(value: Option<&str>) -> Result<Self> {
        match value.map(str::to_ascii_lowercase).as_deref() {
            None
            | Some(
                "chat_completions" | "openai" | "openai_chat" | "openai-chat" | "chat-completions"
                | "chatcompletions",
            ) => Ok(Self::ChatCompletions),
            Some("anthropic_messages" | "anthropic" | "anthropic-messages" | "messages") => {
                Ok(Self::AnthropicMessages)
            }
            Some("codex_responses" | "responses") => Ok(Self::CodexResponses),
            _ => anyhow::bail!("unsupported profile model.api_mode"),
        }
    }
}

#[derive(Subcommand)]
enum ProfileAction {
    Create { name: String },
    Use { name: String },
    List,
}

#[derive(Subcommand)]
enum ApprovalAction {
    /// Show the selected profile's approval policy as JSON.
    Policy,
    List,
    Revoke {
        tool: String,
        rule: String,
    },
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let root = cli
        .state_dir
        .context("set --state-dir or HERMES_RUST_HOME")?;

    let profiles = Profiles::at(root)?;

    match cli.action {
        Action::Chat {
            query,
            retry: _,
            resume,
            fixture,
            model,
            base_url,
            api_mode,
            stream,
            fixture_tools,
            toolsets,
            workspace,
            json,
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            anyhow::ensure!(
                toolsets.contains(&Toolset::File) == workspace.is_some(),
                "--toolset file and --workspace must be specified together"
            );
            let workspace = workspace
                .map(|path| Workspace::open(&path, profiles.state_root()))
                .transpose()
                .context("open tool workspace")?;
            let tools = Tools::new(
                fixture.is_some() || fixture_tools,
                &toolsets,
                workspace,
                &root,
            );
            let mut model = match fixture {
                Some(path) => ChatModel::Fixture(FixtureModel::open(&path)?),
                None => {
                    let config = if model.is_some() && base_url.is_some() {
                        ModelConfig::default()
                    } else {
                        ModelConfig::parse(&profiles::read_config(&root)?)
                            .context("read selected profile model settings")?
                    };
                    let base_url = base_url
                        .or(config.base_url)
                        .context("set --base-url or model.base_url in the selected profile")?;
                    let model = model
                        .or(config.model)
                        .context("set --model or model.default in the selected profile")?;
                    let api_mode = match api_mode {
                        Some(explicit) => explicit,
                        None => ApiMode::configured(config.api_mode.as_deref())?,
                    };
                    let definitions = tools.definitions()?;
                    match api_mode {
                        ApiMode::ChatCompletions => ChatModel::Completions(Completions::new(
                            &base_url,
                            model,
                            stream,
                            definitions,
                        )?),
                        ApiMode::AnthropicMessages => ChatModel::Messages(Messages::new(
                            &base_url,
                            model,
                            stream,
                            definitions,
                        )?),
                        ApiMode::CodexResponses => ChatModel::Responses(Responses::new(
                            &base_url,
                            model,
                            stream,
                            definitions,
                        )?),
                    }
                }
            };
            let input = query.map_or(TurnInput::Retry, TurnInput::New);
            let is_resume = resume.is_some();
            let id = resume.unwrap_or_else(SessionId::new_interactive);
            let mut session = SqliteSession::open(root, id, is_resume)
                .await
                .map_err(anyhow::Error::from_boxed)
                .context("open session")?;
            let cancel = CancellationToken::new();
            let interrupt = cancel.clone();
            let signal = tokio::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    interrupt.cancel();
                }
            });
            let (sender, receiver) = mpsc::channel(32);
            let run = run_turn(
                &mut session,
                &mut model,
                &tools,
                input,
                sender,
                cancel,
                TurnLimits {
                    max_model_calls: 32,
                    timeout: Duration::from_secs(60),
                },
            );
            let output = tokio::task::spawn_blocking(move || render(receiver, json));
            let (result, output) = tokio::join!(run, output);
            signal.abort();
            match result {
                Ok(committed) => {
                    let label = committed.session_id.as_str().escape_debug().to_string();
                    let output_error = || format!("session {label} committed, then output failed");
                    output
                        .with_context(output_error)?
                        .with_context(output_error)?;
                    write_event(
                        TurnEvent::Committed {
                            session_id: committed.session_id,
                            response: committed.response,
                        },
                        json,
                    )
                    .with_context(output_error)?;
                }
                Err(error) => {
                    output??;
                    let id = session.id().as_str().escape_debug();
                    return Err(anyhow::Error::from(error))
                        .with_context(|| format!("session {id}"));
                }
            }
        }
        Action::Transcript { session } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let session = SqliteSession::open(root, session, true)
                .await
                .map_err(anyhow::Error::from_boxed)
                .context("open session")?;
            let messages = session.load().await.map_err(anyhow::Error::from_boxed)?;
            let mut stdout = io::stdout().lock();
            serde_json::to_writer(&mut stdout, &messages)?;
            writeln!(stdout)?;
        }
        Action::Approvals { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let open_grants = async {
                SqliteApprovalGrants::open(root.clone())
                    .await
                    .map_err(anyhow::Error::from_boxed)
                    .context("open profile approval store")
            };
            match action {
                ApprovalAction::Policy => {
                    let source = profiles::read_config(&root)?;
                    let policy = ApprovalPolicy::parse(&source)?;
                    let mut stdout = io::stdout().lock();
                    serde_json::to_writer(&mut stdout, &policy)?;
                    writeln!(stdout)?;
                }
                ApprovalAction::List => {
                    let grants = open_grants
                        .await?
                        .list()
                        .await
                        .map_err(anyhow::Error::from_boxed)?;
                    let mut stdout = io::stdout().lock();
                    for (tool, rule) in grants {
                        writeln!(stdout, "{}\t{}", tool.escape_debug(), rule.escape_debug())?;
                    }
                }
                ApprovalAction::Revoke { tool, rule } => {
                    open_grants
                        .await?
                        .revoke(&tool, &rule)
                        .await
                        .map_err(anyhow::Error::from_boxed)?;
                }
            }
        }
        Action::Profile { action } => {
            if let Some(explicit) = cli.profile.as_deref() {
                profiles.select(Some(explicit))?;
            }
            match action {
                ProfileAction::Create { name } => {
                    let path = profiles.create(&name)?;
                    println!("{}", path.display());
                }
                ProfileAction::Use { name } => profiles.set_active(&name)?,
                ProfileAction::List => {
                    for (name, active) in profiles.list(cli.profile.as_deref())? {
                        println!("{name}{}", if active { " (active)" } else { "" });
                    }
                }
            }
        }
    }

    Ok(())
}

fn render(mut events: mpsc::Receiver<TurnEvent>, json: bool) -> Result<()> {
    let mut open_text_line = false;
    while let Some(event) = events.blocking_recv() {
        if !json {
            match &event {
                TurnEvent::Text { delta } if !delta.is_empty() => {
                    open_text_line = !delta.ends_with('\n');
                }
                TurnEvent::ToolStarted { .. } | TurnEvent::ToolBlocked { .. } if open_text_line => {
                    writeln!(io::stdout().lock())?;
                    open_text_line = false;
                }
                _ => {}
            }
        }
        write_event(event, json)?;
    }
    Ok(())
}

fn write_event(event: TurnEvent, json: bool) -> Result<()> {
    let mut stdout = io::stdout().lock();
    if json {
        serde_json::to_writer(&mut stdout, &event)?;
        writeln!(stdout)?;
    } else {
        match event {
            TurnEvent::Text { delta } => write!(stdout, "{delta}")?,
            TurnEvent::Committed { session_id, .. } => {
                writeln!(stdout)?;
                writeln!(
                    io::stderr().lock(),
                    "Session {}",
                    session_id.as_str().escape_debug()
                )?;
            }
            TurnEvent::ToolStarted { .. }
            | TurnEvent::ToolFinished { .. }
            | TurnEvent::ToolBlocked { .. } => {}
        }
    }
    stdout.flush()?;
    Ok(())
}
