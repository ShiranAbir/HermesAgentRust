#![forbid(unsafe_code)]

mod fixture;

use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use fixture::{FixtureModel, FixtureTools};
use hermes_contracts::{SessionId, TurnEvent};
use hermes_runtime::{Session, TurnLimits, run_turn};
use hermes_sqlite::SqliteSession;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[arg(long, env = "HERMES_RUST_HOME", global = true)]
    state_dir: Option<PathBuf>,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Run a scripted model turn for local development.
    Chat {
        #[arg(short, long)]
        query: String,
        #[arg(short, long)]
        resume: Option<SessionId>,
        #[arg(long)]
        fixture: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Inspect a Rust session transcript as JSON.
    Transcript { session: SessionId },
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let root = cli
        .state_dir
        .context("set --state-dir or HERMES_RUST_HOME")?;

    match cli.action {
        Action::Chat {
            query,
            resume,
            fixture,
            json,
        } => {
            let mut model = FixtureModel::open(&fixture)?;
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
                &FixtureTools,
                query,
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
                    return Err(error.into());
                }
            }
        }
        Action::Transcript { session } => {
            let session = SqliteSession::open(root, session, true)
                .await
                .map_err(anyhow::Error::from_boxed)
                .context("open session")?;
            let messages = session.load().await.map_err(anyhow::Error::from_boxed)?;
            let mut stdout = io::stdout().lock();
            serde_json::to_writer(&mut stdout, &messages)?;
            writeln!(stdout)?;
        }
    }

    Ok(())
}

fn render(mut events: mpsc::Receiver<TurnEvent>, json: bool) -> Result<()> {
    while let Some(event) = events.blocking_recv() {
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
            TurnEvent::ToolStarted { .. } | TurnEvent::ToolFinished { .. } => {}
        }
    }
    stdout.flush()?;
    Ok(())
}
