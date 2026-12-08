#![forbid(unsafe_code)]

mod approvals_cmd;
mod approvals_suggest;
mod auth_cmd;
mod backup_cmd;
mod bundles_cmd;
mod checkpoints_cmd;
mod clipboard_cmd;
mod compaction;
mod completion;
mod config_cmd;
mod cron_doctor;
mod cron_edit;
mod cron_list;
mod cron_notepad_cmd;
mod cron_run;
mod cron_status;
mod cron_tick;
mod debug_cmd;
mod doctor_cmd;
mod dump_cmd;
mod fallback_cmd;
mod gateway_status;
mod hooks_cmd;
mod interactive;
mod logs_cmd;
mod mcp_cmd;
mod mcp_list;
mod mcp_security;
mod memory_cmd;
mod migrate_xai;
mod moa_cmd;
mod model_cmd;
mod monitoring_cmd;
mod plugins_cmd;
mod profile_alias;
mod profile_info;
mod profiles;
mod prompt_size;
mod qmd_export;
mod refresh_prompts;
mod save_transcript;
mod sessions_import;
mod sessions_repair_prompts;
mod sessions_retitle;
mod skills_opt;
mod skills_tap;
mod skills_trust;
mod skin_cmd;
mod slash;
mod slash_registry;
mod status_cmd;
mod tools_cmd;
mod trace_export;
mod usage_cmd;
mod webhook_cmd;

use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use hermes_config::approval::ApprovalPolicy;
use hermes_config::model::ModelConfig;
use hermes_contracts::{SessionId, TurnEvent};
use hermes_gateway::api_server as gateway;
use hermes_gateway::{background_review, session_prompt};
use hermes_providers::{ApiMode, ChatModel, FixtureModel};
use hermes_providers::{auxiliary, custom as providers};
use hermes_runtime::{Session, TurnInput, TurnLimits, run_turn};
use hermes_sqlite::{
    SqliteApprovalGrants, SqliteCronClaims, SqliteSession, import_python_session,
    import_python_sessions,
};
use hermes_tools::{Tools, Toolset, skill_manage, skills_list, workspace::Workspace};
use profiles::Profiles;
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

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
#[allow(clippy::large_enum_variant)]
enum Action {
    /// Run a model turn, or a line-oriented interactive session without `-q`.
    Chat {
        #[arg(short, long)]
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
        api_mode: Option<ApiModeArg>,
        #[arg(long)]
        stream: bool,
        #[arg(long)]
        fixture_tools: bool,
        /// Maximum model calls for this chat turn (0 or a negative value means unlimited).
        #[arg(long, value_name = "N", allow_hyphen_values = true)]
        max_turns: Option<i64>,
        /// Enable a native toolset (replaces the `platform_toolsets.cli` default).
        #[arg(long = "toolset", value_parser = toolset_parser())]
        toolsets: Vec<Toolset>,
        /// Directory the native file toolset is allowed to read.
        #[arg(long, requires = "toolsets")]
        workspace: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Inspect a Rust session transcript as JSON.
    Transcript { session: SessionId },
    /// Inspect context compaction decisions.
    Compaction {
        #[command(subcommand)]
        action: CompactionAction,
    },
    /// Import text and completed tool calls from a Python SQLite snapshot.
    ImportSession {
        #[arg(long)]
        source: PathBuf,
        #[arg(long)]
        session: SessionId,
    },
    /// Import several explicitly selected conversations atomically from a Python SQLite snapshot.
    ImportSessions {
        #[arg(long)]
        source: PathBuf,
        #[arg(long = "session", required = true)]
        sessions: Vec<SessionId>,
    },
    /// List recent sessions in the selected profile.
    Sessions {
        #[command(subcommand)]
        action: SessionsAction,
    },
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
    /// Serve the gateway API or inspect its health.
    Gateway {
        #[command(subcommand)]
        action: Option<GatewayAction>,
    },
    /// Engage the global emergency stop (halt new cron dispatch).
    Pause {
        /// Optional reason stored in the sentinel and shown to users.
        #[arg(long)]
        reason: Option<String>,
    },
    /// Lift the emergency stop set by `hermes pause`.
    Resume,
    /// Manage dynamic webhook subscriptions.
    Webhook {
        #[command(subcommand)]
        action: WebhookAction,
    },
    /// Inspect cron jobs stored in the selected Rust profile.
    Cron {
        #[command(subcommand)]
        action: CronAction,
    },
    /// Inspect configured MCP server summaries without connecting to them.
    Mcp {
        #[command(subcommand)]
        action: McpAction,
    },
    /// List, inspect, enable or disable installed plugins.
    Plugins {
        #[command(subcommand)]
        action: PluginsAction,
    },
    /// Read this machine's clipboard (device-local).
    Clipboard {
        #[command(subcommand)]
        action: ClipboardAction,
    },
    /// List, switch and tweak display skins.
    Skin {
        #[command(subcommand)]
        action: Option<SkinAction>,
    },
    /// Configure Mixture of Agents provider/model slots.
    Moa {
        #[command(subcommand)]
        action: Option<MoaAction>,
    },
    /// Migrate retired models and deprecated settings.
    Migrate {
        #[command(subcommand)]
        action: Option<MigrateAction>,
    },
    /// Create, list, show or delete skill bundles.
    Bundles {
        #[command(subcommand)]
        action: Option<BundlesAction>,
    },
    /// List profile-local SKILL.md metadata without executing skills.
    Skills {
        #[command(subcommand)]
        action: SkillsAction,
    },
    /// View and edit configuration.
    Config {
        #[command(subcommand)]
        action: config_cmd::ConfigAction,
    },
    /// Configure which toolsets are enabled per platform.
    Tools {
        /// Print a summary of enabled toolsets per platform.
        #[arg(long)]
        summary: bool,
        #[command(subcommand)]
        action: Option<tools_cmd::ToolsAction>,
    },
    /// Dump setup summary for support/debugging.
    Dump {
        /// Show redacted API key prefixes instead of just set/not set.
        #[arg(long)]
        show_keys: bool,
    },
    /// Inspect or clear the filesystem checkpoint store.
    Checkpoints {
        #[command(subcommand)]
        action: Option<CheckpointsAction>,
    },
    /// Back up the profile's state files.
    Backup {
        /// Output path for a full zip backup (not ported yet).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Quick snapshot of critical state files.
        #[arg(short, long)]
        quick: bool,
        /// Label for a quick snapshot.
        #[arg(short, long)]
        label: Option<String>,
        /// Keep this many older full backups (default 3).
        #[arg(short, long, default_value_t = 3)]
        keep: usize,
    },
    /// Debug tools: print a redacted support report locally.
    Debug {
        #[command(subcommand)]
        action: DebugAction,
    },
    /// Inspect gateway monitoring (health and diagnostics export).
    Monitoring {
        #[command(subcommand)]
        action: MonitoringAction,
    },
    /// Show usage insights and analytics over session history.
    Insights {
        /// Number of days to analyze.
        #[arg(long, default_value_t = 30)]
        days: u32,
        /// Filter by platform (cli, telegram, discord, etc.).
        #[arg(long)]
        source: Option<String>,
    },
    /// Show the selected default model and registered providers.
    Model {
        /// Also note that live catalog refresh is not ported.
        #[arg(long)]
        refresh: bool,
    },
    /// Ask continuing sessions to rebuild their stored system prompt once.
    RefreshPrompts {
        /// Session ID or unique prefix (default: every session).
        #[arg(long)]
        session: Option<String>,
        /// Print a JSON reply.
        #[arg(long)]
        json: bool,
    },
    /// Show a byte breakdown of the system prompt and tool schemas.
    PromptSize {
        /// Platform to simulate (cli, telegram, discord, ...).
        #[arg(long, default_value = "cli")]
        platform: String,
        /// Emit the breakdown as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show local token and cost usage for the selected profile.
    Usage {
        /// Provider to query (default: the configured model provider).
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        json: bool,
        /// Print local token/cost totals instead of account rate-limit windows.
        #[arg(long)]
        local: bool,
    },
    /// Inspect and revoke shell-script hook approvals.
    Hooks {
        #[command(subcommand)]
        action: Option<HooksAction>,
    },
    /// Inspect pooled provider credentials without exposing secrets.
    /// Deprecated login command (use auth/model/setup).
    Login {
        /// Provider name (ignored).
        #[arg(long)]
        provider: Option<String>,
        #[arg(long)]
        portal_url: Option<String>,
        #[arg(long)]
        inference_url: Option<String>,
        #[arg(long)]
        client_id: Option<String>,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long)]
        no_browser: bool,
        #[arg(long, default_value_t = 15.0)]
        timeout: f64,
        #[arg(long)]
        ca_bundle: Option<String>,
        #[arg(long)]
        insecure: bool,
    },
    /// Clear authentication for an inference provider.
    Logout {
        /// Provider to log out from (default: the active provider).
        #[arg(long)]
        provider: Option<String>,
    },
    Auth {
        #[command(subcommand)]
        action: AuthAction,
    },
    /// Inspect the fallback provider chain.
    Fallback {
        #[command(subcommand)]
        action: Option<FallbackAction>,
    },
    /// Diagnose the selected profile.
    Doctor {
        /// Attempt automatic repairs.
        #[arg(long)]
        fix: bool,
        /// Acknowledge a security advisory.
        #[arg(long)]
        ack: Option<String>,
    },
    /// Show status of all components.
    Status {
        /// Show every section instead of the one-screen summary.
        #[arg(long, alias = "all")]
        full: bool,
        /// Run deep checks (implies --full).
        #[arg(long)]
        deep: bool,
    },
    /// View and filter profile log files.
    Logs {
        /// Log to view: agent (default), errors, gateway, gui, desktop, update, handoff, mcp, or list.
        #[arg(default_value = "agent")]
        log_name: String,
        /// Number of recent lines to show (default 50).
        #[arg(short = 'n', long, default_value_t = 50)]
        lines: usize,
        /// Follow the log in real time.
        #[arg(short, long)]
        follow: bool,
        /// Minimum log level to show (DEBUG, INFO, WARNING, ERROR, CRITICAL).
        #[arg(long)]
        level: Option<String>,
        /// Filter by session ID substring.
        #[arg(long)]
        session: Option<String>,
        /// Show lines since TIME ago (e.g. 1h, 30m, 2d).
        #[arg(long)]
        since: Option<String>,
        /// Filter by component: gateway, agent, tools, cli, cron, gui.
        #[arg(long)]
        component: Option<String>,
    },
    /// Inspect built-in memory, disable an external provider, or erase the built-in stores.
    Memory {
        #[command(subcommand)]
        action: MemoryAction,
    },
    /// Print a shell completion script for bash, zsh or fish.
    Completion {
        #[arg(value_enum, default_value = "bash")]
        shell: completion::Shell,
    },
}

#[derive(Subcommand)]
enum CompactionAction {
    /// Print the trigger, kept window and summary request for a JSON message list.
    Plan {
        #[arg(long)]
        messages: PathBuf,
        #[arg(long, default_value_t = 256_000)]
        context_length: u64,
        #[arg(long, default_value_t = 0.50)]
        threshold: f64,
        #[arg(long)]
        threshold_tokens: Option<u64>,
        #[arg(long)]
        max_tokens: Option<u64>,
        #[arg(long, default_value_t = 3)]
        protect_first_n: usize,
        #[arg(long, default_value_t = 20)]
        protect_last_n: usize,
        #[arg(long, default_value = "")]
        today: String,
        /// Also print the request body this adapter would send for the summary.
        #[arg(long, value_parser = ["anthropic_messages", "codex_responses"])]
        wire_api: Option<String>,
        #[arg(long, default_value = "test-model")]
        wire_model: String,
    },
}

#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
enum SessionsAction {
    /// List human conversations by last activity without opening transcript content.
    List {
        /// Maximum number of sessions to print (1–200).
        #[arg(long, default_value_t = 20)]
        limit: u32,
        /// Include automated and empty sessions.
        #[arg(long)]
        all: bool,
        /// Show only sessions from this source; includes empty sessions.
        #[arg(long)]
        source: Option<String>,
        /// Only sessions whose title contains this substring.
        #[arg(long)]
        title: Option<String>,
        /// Only sessions in one workspace (git repo root or cwd path/basename).
        #[arg(long)]
        workspace: Option<String>,
        /// Only sessions with at least this many messages.
        #[arg(long)]
        min_messages: Option<i64>,
        /// Only sessions with at most this many messages.
        #[arg(long)]
        max_messages: Option<i64>,
        /// Only sessions with at least this many total tokens (input + output).
        #[arg(long)]
        min_tokens: Option<i64>,
        /// Only sessions with at most this many total tokens (input + output).
        #[arg(long)]
        max_tokens: Option<i64>,
        /// Only sessions costing at least this many USD (actual or estimated).
        #[arg(long)]
        min_cost: Option<f64>,
        /// Only sessions costing at most this many USD (actual or estimated).
        #[arg(long)]
        max_cost: Option<f64>,
        /// Only sessions with at least this many tool calls.
        #[arg(long)]
        min_tool_calls: Option<i64>,
        /// Only sessions with at most this many tool calls.
        #[arg(long)]
        max_tool_calls: Option<i64>,
        /// Only sessions active within the last AGE ('5h', '2d') or after an ISO timestamp.
        #[arg(long)]
        newer_than: Option<String>,
        /// Only sessions started before TIME (duration ago or ISO timestamp).
        #[arg(long)]
        before: Option<String>,
        /// Only sessions started at/after TIME (duration ago or ISO timestamp).
        #[arg(long)]
        after: Option<String>,
        /// Only sessions with this end reason.
        #[arg(long)]
        end_reason: Option<String>,
        /// Only sessions whose working directory contains this path.
        #[arg(long)]
        cwd: Option<String>,
        /// Only sessions whose model contains this substring.
        #[arg(long)]
        model: Option<String>,
        /// Only sessions billed through this provider.
        #[arg(long)]
        provider: Option<String>,
        /// Only sessions from this user ID.
        #[arg(long)]
        user: Option<String>,
        /// Only sessions from this chat/channel ID.
        #[arg(long)]
        chat_id: Option<String>,
        /// Only sessions with this chat type.
        #[arg(long)]
        chat_type: Option<String>,
        /// Only sessions whose git branch contains this substring.
        #[arg(long)]
        branch: Option<String>,
    },
    /// Count sessions, messages, sources and database size without loading content.
    Stats,
    /// Delete one session and all its messages.
    Delete {
        /// Session ID or unique prefix to delete.
        session_id: String,
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
    },
    /// Set or change a session's title.
    Rename {
        /// Session ID or unique prefix to rename.
        session_id: String,
        /// New title.
        #[arg(required = true, num_args = 1..)]
        title: Vec<String>,
    },
    /// Pin one or more sessions so they are kept and always listed.
    Pin {
        /// Session IDs or unique prefixes to pin.
        #[arg(required = true, num_args = 1..)]
        session_ids: Vec<String>,
    },
    /// Remove the pin from one or more sessions.
    Unpin {
        /// Session IDs or unique prefixes to unpin.
        #[arg(required = true, num_args = 1..)]
        session_ids: Vec<String>,
    },
    /// Archive sessions older than an age, sparing pinned sessions.
    Archive {
        /// Age threshold: bare days, or a form like 5h, 2d, 1w.
        #[arg(long)]
        older_than: String,
        /// Only sessions from this source.
        #[arg(long)]
        source: Option<String>,
        /// Only sessions whose title contains this substring.
        #[arg(long)]
        title: Option<String>,
        /// Show the candidates without archiving anything.
        #[arg(long)]
        dry_run: bool,
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
    },
    /// Delete sessions older than an age, skipping pinned sessions by default.
    Prune {
        /// Age threshold: bare days, or a form like 5h, 2d, 1w (default 90 days).
        #[arg(long, default_value = "90")]
        older_than: String,
        /// Show the candidates without deleting anything.
        #[arg(long)]
        dry_run: bool,
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
        /// Only sessions from this source.
        #[arg(long)]
        source: Option<String>,
        /// Only sessions whose title contains this substring.
        #[arg(long)]
        title: Option<String>,
        /// Include pinned sessions.
        #[arg(long)]
        include_pinned: bool,
        /// Include already-archived sessions.
        #[arg(long)]
        include_archived: bool,
        /// Delete only never-used sessions (no messages or title) instead of ended sessions.
        #[arg(long)]
        never_active: bool,
    },
    /// Convert the session store's journal mode offline.
    SetJournalMode {
        /// Target journal mode.
        #[arg(value_parser = ["delete", "wal"])]
        mode: String,
        /// Convert another SQLite store instead of the profile's session store.
        #[arg(long)]
        db: Option<PathBuf>,
        /// Proceed when the holder scan fails (the scan is not ported yet).
        #[arg(long)]
        force: bool,
    },
    /// Clear stale bare tool-call marker content from assistant rows.
    CleanMarkers {
        /// Only report the affected rows.
        #[arg(long)]
        dry_run: bool,
        /// Skip the VACUUM INTO backup.
        #[arg(long)]
        no_backup: bool,
    },
    /// Check and repair the session store.
    Repair {
        /// Only report the health check; never modify the store.
        #[arg(long)]
        check_only: bool,
        /// Skip the timestamped backup before a repair.
        #[arg(long)]
        no_backup: bool,
    },
    /// Re-title sessions whose auto-title came from a /skill's own text.
    RetitleSkills {
        /// Write the new titles (default: dry run).
        #[arg(long)]
        apply: bool,
        /// Maximum sessions to examine.
        #[arg(long, default_value_t = 200)]
        limit: u32,
    },
    /// Inspect a source session database for offline recovery.
    Recover {
        /// Source session database (or a preserved backup).
        #[arg(long)]
        source: PathBuf,
        /// New recovery database path (required unless --inspect-only).
        #[arg(long)]
        output: Option<PathBuf>,
        /// Only report canonical table readability; do not create an output database.
        #[arg(long)]
        inspect_only: bool,
        /// Existing directory for a disposable source copy (not used by inspect-only).
        #[arg(long)]
        work_dir: Option<PathBuf>,
        /// Rows committed per recovery batch.
        #[arg(long, default_value_t = 1000)]
        chunk_size: usize,
        /// Best-effort salvage across damaged row ranges (not ported).
        #[arg(long)]
        allow_partial: bool,
        /// JSON report path (defaults to stdout).
        #[arg(long)]
        report: Option<PathBuf>,
    },
    /// Report or clear stored system prompts degraded to a reduced-toolset build.
    RepairPrompts {
        /// Clear the verified prompts (default: report only).
        #[arg(long)]
        apply: bool,
        /// Machine-readable output; with --apply, apply without an interactive confirmation.
        #[arg(long)]
        json: bool,
        /// Destructive override: clear this session even when its stored prompt is healthy.
        session_id: Option<String>,
    },
    /// Optimize the search-index storage layout.
    OptimizeStorage {
        /// Rebuild the index but skip the final VACUUM.
        #[arg(long)]
        no_vacuum: bool,
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
    },
    /// Reclaim space and refresh query planning in the session store.
    Optimize,
    /// List pinned sessions.
    Pinned {
        #[arg(long)]
        json: bool,
    },
    /// Import a Claude Code or Codex CLI session into the profile's store.
    Import {
        /// Which tool to import from (default: infer from the path or pick across both).
        #[arg(long = "from", value_parser = ["claude", "codex"])]
        from_source: Option<String>,
        /// Foreign session JSONL file (skips the picker).
        path: Option<String>,
    },
    /// Export one session as JSON, Markdown or HTML.
    Export {
        /// Session ID or unique prefix to export.
        #[arg(long)]
        session_id: Option<String>,
        /// Bulk md/qmd export: only sessions older than AGE (e.g. 5h, 2d, 90 days).
        #[arg(long)]
        older_than: Option<String>,
        /// Bulk export: only sessions active after AGE/timestamp.
        #[arg(long)]
        newer_than: Option<String>,
        /// Bulk export: only sessions started before AGE/timestamp.
        #[arg(long)]
        before: Option<String>,
        /// Bulk export: only sessions started after AGE/timestamp.
        #[arg(long)]
        after: Option<String>,
        /// Bulk export: filter by session source.
        #[arg(long)]
        source: Option<String>,
        /// Bulk export: filter by session title.
        #[arg(long)]
        title: Option<String>,
        /// Bulk export: print the matching sessions without writing files.
        #[arg(long)]
        dry_run: bool,
        /// After a verified qmd export, delete the exported session (requires --yes).
        #[arg(long)]
        delete_after_verified: bool,
        /// Confirm --delete-after-verified.
        #[arg(short = 'y', long)]
        yes: bool,
        /// Overwrite existing bulk export files.
        #[arg(long)]
        force: bool,
        #[arg(long, value_enum, default_value = "json")]
        format: ExportFormat,
        /// Output file; defaults to sessions/exports/<id>.<ext>.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Redact credentials recognized by the native file redactor.
        #[arg(long)]
        redact: bool,
        /// Export only a filtered view (user-prompts: one record per user prompt).
        #[arg(long, value_parser = ["user-prompts"])]
        only: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
enum ExportFormat {
    Json,
    Jsonl,
    Md,
    Html,
    Qmd,
    Trace,
}

impl ExportFormat {
    fn name(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Jsonl => "jsonl",
            Self::Md => "md",
            Self::Html => "html",
            Self::Qmd => "qmd",
            Self::Trace => "trace",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Trace => "trace.jsonl",
            _ => self.name(),
        }
    }
}

#[derive(Subcommand)]
enum GatewayAction {
    /// Run the gateway API server in the foreground.
    Run,
    /// Start a detached gateway and wait for its pid file.
    Start,
    /// Stop the pid-file gateway and start a fresh one.
    Restart,
    /// Stop the pid-file gateway.
    Stop,
    /// Probe the configured gateway health endpoint.
    Status,
}

#[derive(Subcommand)]
enum IncidentAction {
    /// Close an incident so it stays silent.
    Ack { id: String },
}

#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
enum WebhookAction {
    /// Create or update a webhook subscription.
    #[command(visible_alias = "add")]
    Subscribe {
        /// Route name used in the URL: /webhooks/<name>.
        name: String,
        /// Prompt template with {dot.notation} payload references.
        #[arg(long, default_value = "")]
        prompt: String,
        /// Comma-separated event types to accept.
        #[arg(long, default_value = "")]
        events: String,
        /// What this subscription does.
        #[arg(long, default_value = "")]
        description: String,
        /// Comma-separated skill names to load.
        #[arg(long, default_value = "")]
        skills: String,
        /// Delivery target name (log, telegram, discord, slack, ...).
        #[arg(long, default_value = "log")]
        deliver: String,
        /// Target chat ID for cross-platform delivery.
        #[arg(long, default_value = "")]
        deliver_chat_id: String,
        /// HMAC secret (auto-generated if omitted).
        #[arg(long, default_value = "")]
        secret: String,
        /// Signature scheme this route accepts.
        #[arg(long, value_parser = ["generic", "github", "gitlab", "linear"])]
        signature: Option<String>,
        /// Bind the route to a multiplexed profile.
        #[arg(long)]
        route_profile: Option<String>,
        /// Skip the agent and deliver the rendered prompt directly.
        #[arg(long)]
        deliver_only: bool,
        /// Also write each delivered message into the target chat's session.
        #[arg(long)]
        mirror_to_session: bool,
        /// Filter/transform script under the profile's scripts directory.
        #[arg(long, default_value = "")]
        script: String,
        /// Fire an existing cron job when this route receives an event.
        #[arg(long, default_value = "")]
        cron_job: String,
    },
    /// List all dynamic subscriptions.
    #[command(visible_alias = "ls")]
    List,
    /// Remove a subscription.
    #[command(visible_alias = "rm")]
    Remove { name: String },
    /// Send a test POST to a webhook route (not ported).
    Test {
        name: String,
        #[arg(long, default_value = "")]
        payload: String,
    },
}

#[derive(Subcommand)]
enum CronAction {
    /// Run the current occurrence of a prompt-only job once, without tools or delivery.
    Run {
        job: String,
        /// Use a scripted model fixture instead of the configured provider.
        #[arg(long)]
        fixture: Option<PathBuf>,
        /// Confirm the Python scheduler is stopped for this profile.
        #[arg(long, required = true)]
        confirm_python_scheduler_stopped: bool,
    },
    /// Run one scheduler pass: recover stale claims, run due prompt-only jobs, record outcomes.
    /// Never started implicitly and never loops; there is no outbound delivery.
    Tick {
        /// Explicit opt-in: scheduling stays disabled until cutover.
        #[arg(long, required = true)]
        enable_scheduler_tick: bool,
        /// Confirm the Python scheduler is stopped for this profile.
        #[arg(long, required = true)]
        confirm_python_scheduler_stopped: bool,
        /// Use a scripted model fixture instead of the configured provider.
        #[arg(long)]
        fixture: Option<PathBuf>,
        /// Override the clock with an RFC 3339 instant (testing).
        #[arg(long)]
        now: Option<String>,
        /// Seconds after which an unfinished claim is considered stale.
        #[arg(long, default_value_t = cron_tick::DEFAULT_CLAIM_TTL_SECONDS)]
        claim_ttl_seconds: i64,
    },
    /// Read or write a job's durable key/value notepad.
    Notepad {
        /// Job ID the notepad belongs to.
        job_id: String,
        /// Action to perform; defaults to list.
        #[arg(value_enum, default_value_t = cron_notepad_cmd::NotepadAction::List)]
        notepad_action: cron_notepad_cmd::NotepadAction,
        /// Notepad key (get/set/delete).
        key: Option<String>,
        /// Value to store (set).
        value: Option<String>,
    },
    /// List or acknowledge durable cron failure incidents.
    Incidents {
        #[command(subcommand)]
        action: Option<IncidentAction>,
        /// Only incidents in this state.
        #[arg(long)]
        state: Option<String>,
        /// Print incidents as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Release a job's outstanding durable claim (live-process cancellation is not ported).
    Cancel {
        /// Job ID whose claim to release.
        job: String,
        /// Optional note recorded with the cancellation.
        #[arg(long)]
        reason: Option<String>,
    },
    /// List durable cron execution attempts.
    #[command(visible_alias = "history")]
    Runs {
        /// Only attempts for this job ID.
        job: Option<String>,
        /// Maximum number of attempts to print.
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Show the local scheduler status for active jobs.
    #[command(name = "status")]
    CronStatus,
    /// Run read-only health checks over active jobs.
    Doctor,
    /// Inspect the Rust outcome for the current job occurrence.
    Outcome {
        job: String,
        /// Inspect a specific RFC 3339 occurrence, even after the job changes or is deleted.
        #[arg(long)]
        occurrence: Option<String>,
    },
    /// Inspect an unfinished claim after interruption.
    Claim { job: String },
    /// Resolve a stopped claim after inspecting its session and effects.
    Resolve {
        job: String,
        #[arg(long)]
        token: String,
        #[arg(long, value_enum)]
        outcome: cron_run::Resolution,
        /// Confirm the original execution has stopped.
        #[arg(long, required = true)]
        confirm_stopped: bool,
    },
    /// Pause a scheduled job.
    Pause { job: String },
    /// Resume a paused job or re-arm a completed one-shot.
    Resume {
        job: String,
        /// Re-arm a one-shot at this schedule (timestamp or 'in 30m').
        #[arg(long)]
        at: Option<String>,
        /// Re-arm a one-shot to run now.
        #[arg(long)]
        run_now: bool,
    },
    /// Create a scheduled job from a schedule and prompt.
    #[command(visible_alias = "add")]
    Create {
        /// Schedule like '30m', 'every 2h', 'in 30m', an ISO timestamp or '0 9 * * *'.
        schedule: String,
        /// Self-contained prompt or task instruction.
        prompt: Option<String>,
        /// Optional human-friendly job name.
        #[arg(long)]
        name: Option<String>,
        /// Delivery target; only local is ported.
        #[arg(long)]
        deliver: Option<String>,
        /// Optional repeat count.
        #[arg(long)]
        repeat: Option<i64>,
        /// Create the job paused.
        #[arg(long)]
        paused: bool,
        /// Auditable reason recorded with --paused.
        #[arg(long)]
        paused_reason: Option<String>,
        /// Pin the schedule's IANA wall-clock timezone.
        #[arg(long)]
        timezone: Option<String>,
        /// Catch-up window override for cron schedules (0 = never catch up).
        #[arg(long)]
        grace_minutes: Option<i64>,
        /// Enable catch-up of missed cron runs.
        #[arg(long)]
        catch_up: bool,
        /// Disable catch-up of missed cron runs.
        #[arg(long)]
        no_catch_up: bool,
        /// Wrap the response with a cron preamble.
        #[arg(long)]
        wrap_response: bool,
        /// Do not wrap the response.
        #[arg(long)]
        no_wrap_response: bool,
        /// Pin this job to a specific inference model.
        #[arg(long)]
        model: Option<String>,
        /// Provider paired with --model.
        #[arg(long)]
        provider: Option<String>,
        /// Base URL paired with --model.
        #[arg(long)]
        base_url: Option<String>,
        /// Lock the current main model and provider onto this job.
        #[arg(long)]
        pin: bool,
        /// Attach a skill (repeatable).
        #[arg(long)]
        skill: Vec<String>,
        /// Path to a script under the profile's scripts directory.
        #[arg(long)]
        script: Option<String>,
        /// Run the script directly without the LLM.
        #[arg(long)]
        no_agent: bool,
        /// Monitor source script run before the agent each tick.
        #[arg(long)]
        monitor_script: Option<String>,
        /// Monitor source URL fetched before the agent each tick.
        #[arg(long)]
        monitor_url: Option<String>,
        /// Absolute working directory for the job.
        #[arg(long)]
        workdir: Option<String>,
        /// Python interpreter for .py scripts.
        #[arg(long)]
        interpreter: Option<String>,
        /// Enable run-to-run continuity (context_from self).
        #[arg(long)]
        continuity: bool,
        /// Override the failure delivery target ('' clears it).
        #[arg(long)]
        failure_deliver: Option<String>,
        /// Pin this job's reasoning effort.
        #[arg(long)]
        reasoning_effort: Option<String>,
    },
    /// Edit an existing scheduled job.
    Edit {
        /// Job id or unique id prefix.
        job: String,
        /// New schedule.
        #[arg(long)]
        schedule: Option<String>,
        /// New prompt or task instruction.
        #[arg(long)]
        prompt: Option<String>,
        /// New human-friendly job name.
        #[arg(long)]
        name: Option<String>,
        /// New delivery target; only local is ported.
        #[arg(long)]
        deliver: Option<String>,
        /// New repeat count.
        #[arg(long)]
        repeat: Option<i64>,
        /// New IANA wall-clock timezone for cron schedules.
        #[arg(long)]
        timezone: Option<String>,
        /// New catch-up window override for cron schedules (0 = never catch up).
        #[arg(long)]
        grace_minutes: Option<i64>,
        /// Enable catch-up of missed cron runs.
        #[arg(long)]
        catch_up: bool,
        /// Disable catch-up of missed cron runs.
        #[arg(long)]
        no_catch_up: bool,
        /// Wrap the response with a cron preamble.
        #[arg(long)]
        wrap_response: bool,
        /// Do not wrap the response.
        #[arg(long)]
        no_wrap_response: bool,
        /// Pin this job to a specific inference model.
        #[arg(long)]
        model: Option<String>,
        /// Provider paired with --model.
        #[arg(long)]
        provider: Option<String>,
        /// Base URL paired with --model.
        #[arg(long)]
        base_url: Option<String>,
        /// Lock the current main model and provider onto this job.
        #[arg(long)]
        pin: bool,
        /// Release the job's model/provider pin.
        #[arg(long)]
        unpin: bool,
        /// Replace the job's skills with this set (repeatable).
        #[arg(long)]
        skill: Vec<String>,
        /// Append a skill without replacing the existing list (repeatable).
        #[arg(long)]
        add_skill: Vec<String>,
        /// Remove a specific attached skill (repeatable).
        #[arg(long)]
        remove_skill: Vec<String>,
        /// Remove all attached skills from the job.
        #[arg(long)]
        clear_skills: bool,
        /// New script path (empty clears it).
        #[arg(long)]
        script: Option<String>,
        /// Enable no-agent script mode.
        #[arg(long)]
        no_agent: bool,
        /// Disable no-agent script mode.
        #[arg(long)]
        agent: bool,
        /// New monitor source script (empty clears it).
        #[arg(long)]
        monitor_script: Option<String>,
        /// New monitor source URL (empty clears it).
        #[arg(long)]
        monitor_url: Option<String>,
        /// New absolute working directory (empty clears it).
        #[arg(long)]
        workdir: Option<String>,
        /// New Python interpreter (empty clears it).
        #[arg(long)]
        interpreter: Option<String>,
        /// Enable run-to-run continuity (context_from self).
        #[arg(long)]
        continuity: bool,
        /// Disable continuity while preserving other context_from refs.
        #[arg(long)]
        no_continuity: bool,
        /// Override the failure delivery target (empty clears it).
        #[arg(long)]
        failure_deliver: Option<String>,
        /// Pin this job's reasoning effort (empty clears it).
        #[arg(long)]
        reasoning_effort: Option<String>,
    },
    /// Remove a scheduled job by id or unique prefix.
    #[command(visible_aliases = ["rm", "delete"])]
    Remove { job: String },
    /// Enable a scheduled job.
    Enable { job: String },
    /// Disable a scheduled job.
    Disable { job: String },
    /// List scheduled jobs from the selected profile's local cron store.
    List {
        /// Include disabled and completed jobs.
        #[arg(long)]
        all: bool,
        /// Print stable JSON fields for scripting.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum McpAction {
    /// Add an MCP server entry to config.yaml.
    Add {
        /// Server name used as the config key.
        name: String,
        /// HTTP/SSE endpoint URL.
        #[arg(long)]
        url: Option<String>,
        /// Stdio command (e.g. npx).
        #[arg(long)]
        command: Option<String>,
        /// Arguments for the stdio command.
        #[arg(long, num_args = 0.., allow_hyphen_values = true)]
        args: Vec<String>,
        /// Environment variables for stdio servers (KEY=VALUE).
        #[arg(long, num_args = 0.., value_name = "KEY=VALUE")]
        env: Vec<String>,
        /// Auth method (oauth or header).
        #[arg(long, value_parser = ["oauth", "header"])]
        auth: Option<String>,
        /// Bearer token for --auth header.
        #[arg(long)]
        token: Option<String>,
        /// Timeout in seconds for the initial connection and tool discovery.
        #[arg(long)]
        connect_timeout: Option<f64>,
    },
    /// Remove an MCP server entry by name.
    #[command(visible_alias = "rm")]
    Remove {
        name: String,
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
    },
    /// List configured MCP servers using safe summary fields.
    #[command(visible_alias = "ls")]
    List {
        /// Print stable JSON metadata for scripting.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum PluginsAction {
    /// List installed plugins.
    #[command(alias = "ls")]
    List {
        /// Show only enabled plugins.
        #[arg(long)]
        enabled: bool,
        /// Show only user-installed plugins (hides bundled).
        #[arg(long)]
        user: bool,
        /// Hide bundled plugins.
        #[arg(long)]
        no_bundled: bool,
        /// Print compact plain-text output instead of the table view.
        #[arg(long)]
        plain: bool,
        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show details for one plugin.
    #[command(alias = "info")]
    Show {
        /// Plugin name or key to show.
        name: String,
    },
    /// Enable a disabled plugin.
    Enable {
        /// Plugin name or key to enable.
        name: String,
    },
    /// Disable a plugin without removing it.
    Disable {
        /// Plugin name or key to disable.
        name: String,
    },
    /// View a plugin's declared settings.
    #[command(alias = "configure", alias = "settings")]
    Config {
        /// Plugin name or key to configure.
        name: String,
    },
    /// Show declared vs granted capabilities per plugin.
    Capabilities {
        /// Plugin id to inspect (omit to list all).
        name: Option<String>,
    },
    /// Show or set unattended plugin updates (plugins.auto_apply).
    #[command(alias = "autoupdate")]
    AutoUpdate {
        /// on or off (omit to show the current setting).
        #[arg(value_parser = ["on", "off"])]
        state: Option<String>,
    },
    /// Remove an installed plugin.
    #[command(alias = "rm", alias = "uninstall")]
    Remove {
        /// Plugin directory name or key to remove.
        name: String,
    },
    /// Declarative, shareable plugin sets (hermes-pack.yaml).
    Pack {
        #[command(subcommand)]
        action: PackAction,
    },
    /// Validate a plugin directory for catalog admission.
    Validate {
        /// Path to the plugin directory.
        path: String,
        /// Print machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// List plugin idle tasks or pause/resume one.
    IdleTasks {
        /// Plugin id (required with --pause/--resume).
        plugin: Option<String>,
        /// Stop running TASK until resumed.
        #[arg(long, conflicts_with = "resume")]
        pause: Option<String>,
        /// Resume a paused TASK.
        #[arg(long, conflicts_with = "pause")]
        resume: Option<String>,
    },
}

#[derive(Subcommand)]
enum CheckpointsAction {
    /// Show total size, project count and per-project breakdown.
    #[command(alias = "list")]
    Status {
        /// Max projects to list.
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Delete orphan/stale checkpoints and reclaim store space.
    Prune {
        /// Drop projects whose last_touch is older than N days.
        #[arg(long, default_value_t = 7)]
        retention_days: i64,
        /// Store size cap in MB (reported; history shrinking remains unported).
        #[arg(long, default_value_t = 500)]
        max_size_mb: i64,
        /// Skip deleting projects whose workdir no longer exists.
        #[arg(long)]
        keep_orphans: bool,
        /// Skip the orphan-deletion confirmation.
        #[arg(short = 'f', long)]
        force: bool,
    },
    /// Delete the entire checkpoint base (all /rollback history).
    Clear {
        /// Skip the confirmation.
        #[arg(short = 'f', long)]
        force: bool,
    },
    /// Delete only the legacy-<ts>/ archives from v1 migration.
    ClearLegacy {
        /// Skip the confirmation.
        #[arg(short = 'f', long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum PackAction {
    /// Emit a pack YAML for the current install on stdout.
    Export {
        /// Only include plugins currently in plugins.enabled.
        #[arg(long)]
        enabled_only: bool,
        /// Pack name to embed in the exported YAML.
        #[arg(long, default_value = "my-hermes-pack")]
        name: String,
    },
    /// Dry-run: parse and display a pack without installing.
    Show {
        /// Path to a hermes-pack.yaml file.
        source: String,
    },
}

#[derive(Subcommand)]
enum ClipboardAction {
    /// Write the clipboard image to a file.
    Image {
        /// File to write (overwritten).
        #[arg(long)]
        out: PathBuf,
        /// Print one JSON object on stdout.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SkinAction {
    /// List available skins.
    List,
    /// Switch the active skin.
    Use { name: String },
    /// Set one color of the active skin in place.
    Set {
        /// Color key (e.g. ui_tool, ui_accent, background).
        key: String,
        /// Hex color (#rrggbb).
        value: String,
        /// Target a specific skin instead of the active one.
        #[arg(long)]
        skin: Option<String>,
    },
}

#[derive(Subcommand)]
enum MoaAction {
    /// Show current MoA model slots.
    #[command(visible_alias = "ls")]
    List,
    /// Interactively pick MoA models (not ported).
    #[command(visible_alias = "config")]
    Configure { name: Option<String> },
    /// Delete a MoA preset.
    #[command(visible_alias = "rm")]
    Delete { name: String },
}

#[derive(Subcommand)]
enum MigrateAction {
    /// Rewrite xAI models retired on May 15, 2026 in config.yaml.
    Xai {
        /// Rewrite config.yaml in-place (default: dry-run).
        #[arg(long)]
        apply: bool,
        /// Skip the timestamped backup when applying.
        #[arg(long)]
        no_backup: bool,
    },
}

#[derive(Subcommand)]
enum BundlesAction {
    /// List installed skill bundles.
    List,
    /// Show one bundle's contents.
    Show { name: String },
    /// Create a bundle from one or more skills.
    Create {
        name: String,
        /// Skill name to include (repeatable).
        #[arg(short = 's', long = "skill")]
        skills: Vec<String>,
        /// Human-readable description shown in listings.
        #[arg(short = 'd', long, default_value = "")]
        description: String,
        /// Extra guidance prepended to the loaded skill content.
        #[arg(short = 'i', long, default_value = "")]
        instruction: String,
        /// Overwrite an existing bundle with the same name.
        #[arg(short = 'f', long)]
        force: bool,
    },
    /// Delete a skill bundle.
    Delete { name: String },
    /// Re-scan the bundles directory and report changes.
    Reload,
}

#[derive(Subcommand)]
enum SkillsAction {
    /// Stop bundled skills from being seeded into this profile.
    OptOut {
        /// Also delete already-present unmodified bundled skills (not ported).
        #[arg(long)]
        remove: bool,
        /// Skip confirmation when using --remove.
        #[arg(long)]
        yes: bool,
    },
    /// Re-enable bundled-skill seeding (undo opt-out).
    OptIn {
        /// Re-seed bundled skills after removing the marker (not ported).
        #[arg(long)]
        sync: bool,
    },
    /// Trust a project so its repo-local skills load.
    Trust {
        /// Project root (default: nearest ancestor with .git).
        path: Option<String>,
    },
    /// Revoke project-skill trust for a repo.
    Untrust {
        /// Project root (default: nearest ancestor with .git).
        path: Option<String>,
    },
    /// Manage custom GitHub skill sources.
    Tap {
        #[command(subcommand)]
        action: SkillsTapAction,
    },
    /// List installed skills from the selected profile's skills directory.
    List {
        /// Restrict to installed source types; only profile-local skills are loaded by this port.
        #[arg(long, default_value = "all", value_parser = ["all", "hub", "builtin", "local"])]
        source: String,
        /// Hide skills disabled in the selected profile's config.yaml.
        #[arg(long)]
        enabled_only: bool,
        /// Print stable JSON metadata for scripting.
        #[arg(long)]
        json: bool,
    },
    /// Show a bounded preview of an installed profile-local skill without loading it.
    #[command(alias = "show", alias = "info")]
    Inspect {
        /// Installed skill name or profile-relative path.
        identifier: String,
        /// Print stable JSON metadata and the bounded SKILL.md preview.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SkillsTapAction {
    /// List configured taps.
    List,
    /// Add a GitHub repo as a skill source.
    Add {
        /// GitHub repo (e.g. owner/repo).
        repo: String,
        /// Skills path inside the repo.
        #[arg(long, default_value = "skills/")]
        path: String,
    },
    /// Remove a tap by repo name.
    #[command(alias = "rm")]
    Remove { name: String },
}

#[derive(Subcommand)]
enum HooksAction {
    /// List configured hooks with matcher, timeout and consent state.
    #[command(visible_alias = "ls")]
    List,
    /// Remove a command's allowlist entries.
    #[command(visible_aliases = ["remove", "rm"])]
    Revoke { command: String },
    /// Fire the configured hooks for one event with a synthetic payload.
    Test {
        /// Hook event to fire.
        event: String,
        /// Override the synthetic tool name and apply tool matchers.
        #[arg(long)]
        for_tool: Option<String>,
        /// JSON object merged into the synthetic payload.
        #[arg(long)]
        payload_file: Option<PathBuf>,
    },
    /// Check each hook's script and allowlist state without running it.
    Doctor,
}

#[derive(Subcommand)]
enum DebugAction {
    /// Build a support report (upload is not ported; use --local).
    Share {
        /// Log lines per file.
        #[arg(long, default_value_t = 200)]
        lines: usize,
        /// Print the report locally instead of uploading.
        #[arg(long)]
        local: bool,
        /// Skip the confirmation prompt when uploading.
        #[arg(short = 'y', long)]
        yes: bool,
        /// Upload the bundle to Nous storage (not ported).
        #[arg(long)]
        nous: bool,
        /// Disable secret redaction.
        #[arg(long)]
        no_redact: bool,
    },
    /// Delete uploaded pastes (not ported).
    Delete {
        /// Paste URLs to delete.
        urls: Vec<String>,
    },
}

#[derive(Subcommand)]
enum MonitoringAction {
    /// Show monitoring settings, export state and redaction posture.
    Status,
}

#[derive(Subcommand)]
enum AuthAction {
    /// Add an API-key credential to a provider's pool.
    Add {
        /// Provider id (for example: anthropic, openrouter, deepseek).
        provider: String,
        /// Credential type; only api-key is ported.
        #[arg(long = "type")]
        auth_type: Option<String>,
        /// Optional display label.
        #[arg(long)]
        label: Option<String>,
        /// Place the new credential at this priority.
        #[arg(long, allow_hyphen_values = true)]
        priority: Option<i64>,
        /// API key value.
        #[arg(long)]
        api_key: Option<String>,
    },
    /// List stored provider credentials and pool labels.
    List {
        #[arg(long)]
        provider: Option<String>,
    },
    /// Show one provider's stored state.
    Status { provider: String },
    /// Refresh a pooled OAuth credential (not ported).
    Refresh {
        provider: String,
        /// Credential index (1-based), entry id or exact label.
        target: Option<String>,
    },
    /// Revoke a remote OAuth account (not ported).
    Disconnect { provider: String },
    /// Upgrade the free tier to a Nous account (not ported).
    Upgrade,
    /// Clear exhaustion status for a provider's credentials.
    Reset {
        provider: String,
        /// Credential index (1-based), entry id or exact label; omit to reset all.
        target: Option<String>,
    },
    /// Move a pooled credential to a priority position.
    Priority {
        provider: String,
        /// Credential index (1-based), entry id or exact label.
        target: String,
        /// New zero-based priority; others are renumbered.
        #[arg(allow_hyphen_values = true)]
        priority: i64,
    },
    /// Remove one pooled credential by index, id or exact label.
    Remove { provider: String, target: String },
    /// Log out a provider and clear its stored auth state.
    Logout { provider: String },
}

#[derive(Subcommand)]
enum FallbackAction {
    /// Show the current fallback chain.
    #[command(visible_alias = "ls")]
    List,
    /// Check each entry's provider and credential without starting a session.
    Check {
        /// Also send one live inference request per entry (not ported).
        #[arg(long)]
        live: bool,
        /// Print the results as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Pick an entry to delete from the chain.
    #[command(visible_alias = "rm")]
    Remove,
    /// Remove all fallback entries.
    Clear {
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum MemoryAction {
    /// Show built-in memory settings and the configured external provider.
    Status,
    /// Disable the external memory provider (built-in memory stays active).
    Off,
    /// Erase built-in memory files after listing them.
    Reset {
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
        /// Which store to reset: all (default), memory, or user.
        #[arg(long, default_value = "all", value_parser = ["all", "memory", "user"])]
        target: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
enum ApiModeArg {
    #[value(name = "chat_completions")]
    ChatCompletions,
    #[value(name = "anthropic_messages")]
    AnthropicMessages,
    #[value(name = "codex_responses")]
    CodexResponses,
}

impl From<ApiModeArg> for ApiMode {
    fn from(arg: ApiModeArg) -> Self {
        match arg {
            ApiModeArg::ChatCompletions => Self::ChatCompletions,
            ApiModeArg::AnthropicMessages => Self::AnthropicMessages,
            ApiModeArg::CodexResponses => Self::CodexResponses,
        }
    }
}

#[derive(Subcommand)]
enum ProfileAction {
    /// Show a profile's distribution manifest.
    Info {
        /// Profile name.
        profile_name: String,
    },
    /// Create or remove a wrapper alias under ~/.local/bin.
    Alias {
        /// Profile to wrap.
        profile_name: String,
        /// Custom alias name (default: the profile name).
        #[arg(long)]
        name: Option<String>,
        /// Remove the wrapper instead of creating it.
        #[arg(long)]
        remove: bool,
    },
    Create {
        name: String,
        /// Copy config.yaml, .env, SOUL.md and skills/ from the selected profile.
        #[arg(long)]
        clone: bool,
        /// Copy the source profile's full state except sessions, cron, backups, snapshots and logs.
        #[arg(long)]
        clone_all: bool,
        /// Clone from this profile instead of the selected one.
        #[arg(long)]
        clone_from: Option<String>,
        /// Profile description written to profile.yaml.
        #[arg(long)]
        description: Option<String>,
        /// Opt out of bundled-skill seeding.
        #[arg(long)]
        no_skills: bool,
    },
    Use {
        name: String,
    },
    List,
    /// Show supported, non-secret profile details.
    Show {
        name: String,
    },
    /// Read or set a profile's description.
    Describe {
        name: String,
        /// Set the description to this text.
        #[arg(long)]
        text: Option<String>,
    },
    /// Rename a named profile.
    Rename {
        old_name: String,
        new_name: String,
    },
    /// Delete a named profile and all its state.
    Delete {
        name: String,
        /// Skip the confirmation prompt.
        #[arg(short = 'y', long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum ApprovalAction {
    /// Show the selected profile's approval policy as JSON.
    Policy,
    List,
    /// Dry-run the approval verdict for a command.
    Test {
        /// Terminal backend type to evaluate against (only local is ported).
        #[arg(long, default_value = "local")]
        env_type: String,
        #[arg(long)]
        json: bool,
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, num_args = 1..)]
        command: Vec<String>,
    },
    /// Propose command_allowlist entries from past approvals.
    Suggest {
        /// Merge the numbered proposals (from a prior run) into command_allowlist.
        #[arg(long)]
        apply: Option<String>,
        /// Emit machine-readable JSON instead of human-readable text.
        #[arg(long)]
        json: bool,
        /// How far back to scan session history (0 = all).
        #[arg(long, default_value_t = 90)]
        days: i64,
        /// Minimum approval count for a pattern to be proposed.
        #[arg(long, default_value_t = 2)]
        min_count: i64,
        /// Maximum number of proposals to show.
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Path to an alternate session database.
        #[arg(long)]
        db: Option<PathBuf>,
    },
    /// Import `command_allowlist` from an upstream profile's config.yaml as permanent grants.
    ImportAllowlist {
        /// The upstream profile's config.yaml.
        #[arg(long)]
        source: PathBuf,
    },
    Revoke {
        tool: String,
        rule: String,
    },
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    // Completion needs no profile, but names profiles under the selected (or default) state dir.
    if let Action::Completion { shell } = &cli.action {
        let root = cli.state_dir.clone().unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .unwrap_or_default()
                .join(".hermes")
        });
        println!("{}", completion::script(*shell, &root.join("profiles")));
        return Ok(());
    }
    let root = cli
        .state_dir
        .context("set --state-dir or HERMES_RUST_HOME")?;

    let profiles_dir = root.join("profiles");
    let profiles = Profiles::at(root)?;

    match cli.action {
        Action::Chat {
            query,
            retry,
            resume,
            fixture,
            model,
            base_url,
            api_mode,
            stream,
            fixture_tools,
            max_turns,
            toolsets,
            workspace,
            json,
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            anyhow::ensure!(
                (toolsets.contains(&Toolset::FILE) || toolsets.contains(&Toolset::TERMINAL))
                    == workspace.is_some(),
                "--workspace must be specified together with --toolset file or terminal"
            );
            let workspace = workspace
                .map(|path| Workspace::open(&path, profiles.state_root()))
                .transpose()
                .context("open tool workspace")?;
            let interactive_chat = query.is_none() && !retry;
            // Interactive chat uses the profile's toolsets. One-shot chat retains explicit tool selection.
            let toolsets = if toolsets.is_empty() && interactive_chat && !fixture_tools {
                hermes_tools::cli_default_toolsets(&profiles::read_config(&root)?)
                    .context("read selected profile toolsets")?
            } else {
                toolsets
            };
            let mut tools = Tools::new(
                fixture.is_some() || fixture_tools,
                &toolsets,
                workspace,
                &root,
            );
            let is_resume = resume.is_some();
            let id = resume.unwrap_or_else(SessionId::new_interactive);
            // Open the session before pinning its prompt: pinning writes a metadata row, and a
            // fresh open refuses an ID that already has metadata.
            let mut session = SqliteSession::open(root.clone(), id.clone(), is_resume)
                .await
                .map_err(anyhow::Error::from_boxed)
                .context("open session")?;
            // A session keeps the system prompt it started with; a new one assembles it fresh.
            let system_prompt =
                session_prompt::resolve(&root, &id, &mut tools, profiles::read_soul(&root)?)
                    .await?;
            let profile_config = ModelConfig::parse(&profiles::read_config(&root)?)
                .context("read selected profile model settings")?;
            let max_model_calls = max_turns
                .map(|value| {
                    if value <= 0 {
                        usize::MAX
                    } else {
                        usize::try_from(value).unwrap_or(usize::MAX)
                    }
                })
                .or(profile_config.max_turns)
                .unwrap_or(32);
            let cache_ttl = profile_config.cache_ttl;
            let route_ttl_ceilings = profile_config.route_ttl_ceilings.clone();
            let compaction = Some(compaction::policy(&profile_config));
            let mut provider_name: Option<String> = None;
            let mut review_main: Option<background_review::MainRoute> = None;
            let mut model = match fixture {
                Some(path) => ChatModel::Fixture(FixtureModel::open(&path)?),
                None => {
                    let explicit_config = ModelConfig::default();
                    let config = if model.is_some() && base_url.is_some() {
                        &explicit_config
                    } else {
                        &profile_config
                    };
                    let api_mode = api_mode.map(ApiMode::from);
                    let custom = providers::main_route(config, base_url.as_deref(), api_mode);
                    let base_url = base_url
                        .or_else(|| custom.as_ref().map(|route| route.base_url.clone()))
                        .or(config.base_url.clone())
                        .context("set --base-url or model.base_url in the selected profile")?;
                    let model = model
                        .or(config.model.clone())
                        .or_else(|| custom.as_ref().and_then(|route| route.model.clone()))
                        .context("set --model or model.default in the selected profile")?;
                    let api_mode = match &custom {
                        Some(route) => route.mode,
                        None => ApiMode::resolve(api_mode, config.api_mode.as_deref(), &base_url)?,
                    };
                    provider_name =
                        custom
                            .as_ref()
                            .map(|route| route.provider.clone())
                            .or_else(|| {
                                config
                                    .provider
                                    .clone()
                                    .filter(|name| !name.eq_ignore_ascii_case("auto"))
                            });
                    let custom_providers = config.custom_providers.clone();
                    let definitions = tools.definitions()?;
                    let compression = &config.compression;
                    let main_model_name = model.clone();
                    let built = providers::build(providers::Build {
                        base_url: &base_url,
                        model,
                        mode: api_mode,
                        stream,
                        definitions,
                        system_prompt,
                        cache_ttl,
                        route_ttl_ceilings: &route_ttl_ceilings,
                        reasoning: profile_config.reasoning_for_model(&main_model_name),
                    })?;
                    let built = match &custom {
                        Some(route) => providers::finish(built, route)?,
                        None => built,
                    };
                    review_main = Some(background_review::MainRoute {
                        base_url: base_url.clone(),
                        model: main_model_name.clone(),
                        mode: api_mode,
                        cache_ttl,
                        route_ttl_ceilings: route_ttl_ceilings.clone(),
                        reasoning: profile_config.reasoning_for_model(&main_model_name),
                        custom: custom.map(std::sync::Arc::new),
                    });
                    auxiliary::apply(built, &main_model_name, compression, &custom_providers)
                }
            };
            if interactive_chat {
                let reviewer = review_main.map(|main| {
                    background_review::Reviewer::new(
                        background_review::ReviewSetup {
                            root: root.clone(),
                            custom_providers: profile_config.custom_providers.clone(),
                            memory_available: tools.has_tool("memory"),
                            skills_available: tools.has_tool(skill_manage::TOOL),
                            files: tools.read_only_file_tools(),
                        },
                        main,
                    )
                });
                interactive::run(interactive::Setup {
                    root,
                    session,
                    model,
                    tools,
                    max_model_calls,
                    compaction,
                    json,
                    provider: provider_name,
                    stream,
                    reviewer,
                })
                .await?;
            } else {
                let input = query.map_or(TurnInput::Retry, TurnInput::New);
                run_one_turn(
                    &root,
                    &mut session,
                    &mut model,
                    &tools,
                    input,
                    max_model_calls,
                    Duration::from_secs(60),
                    compaction,
                    json,
                )
                .await?;
            }
        }
        Action::Compaction {
            action:
                CompactionAction::Plan {
                    messages,
                    context_length,
                    threshold,
                    threshold_tokens,
                    max_tokens,
                    protect_first_n,
                    protect_last_n,
                    today,
                    wire_api,
                    wire_model,
                },
        } => compaction::plan(compaction::PlanArgs {
            messages,
            context_length,
            threshold,
            threshold_tokens,
            max_tokens,
            protect_first_n,
            protect_last_n,
            today,
            wire_api,
            wire_model,
        })?,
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
        Action::ImportSession { source, session } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let source_id = session.clone();
            let count = tokio::task::spawn_blocking(move || {
                import_python_session(&source, &root, &source_id)
            })
            .await?
            .map_err(anyhow::Error::from_boxed)
            .context("import Python session")?;
            let mut stdout = io::stdout().lock();
            serde_json::to_writer(
                &mut stdout,
                &serde_json::json!({
                    "success": true,
                    "session_id": session,
                    "messages_imported": count,
                }),
            )?;
            writeln!(stdout)?;
        }
        Action::ImportSessions { source, sessions } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let imported = tokio::task::spawn_blocking(move || {
                import_python_sessions(&source, &root, &sessions)
            })
            .await?
            .map_err(anyhow::Error::from_boxed)
            .context("import Python sessions atomically")?;
            let mut stdout = io::stdout().lock();
            serde_json::to_writer(
                &mut stdout,
                &serde_json::json!({
                    "success": true,
                    "sessions_imported": imported.into_iter().map(|(id, count)| {
                        serde_json::json!({"session_id": id, "messages_imported": count})
                    }).collect::<Vec<_>>(),
                }),
            )?;
            writeln!(stdout)?;
        }
        Action::Sessions {
            action:
                SessionsAction::List {
                    limit,
                    all,
                    source,
                    title,
                    workspace,
                    min_messages,
                    max_messages,
                    min_tokens,
                    max_tokens,
                    min_cost,
                    max_cost,
                    min_tool_calls,
                    max_tool_calls,
                    newer_than,
                    before,
                    after,
                    end_reason,
                    cwd,
                    model,
                    provider,
                    user,
                    chat_id,
                    chat_type,
                    branch,
                },
        } => {
            anyhow::ensure!(limit <= 200, "--limit must be between 0 and 200");
            let root = profiles.select(cli.profile.as_deref())?;
            let now = chrono::Utc::now().timestamp() as f64;
            let parse_time = |value: &str| -> Result<f64> {
                if let Ok(seconds) = parse_age_seconds(value) {
                    return Ok(now - seconds);
                }
                if let Ok(instant) = chrono::DateTime::parse_from_rfc3339(value) {
                    return Ok(instant.timestamp() as f64);
                }
                for format in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"] {
                    if let Ok(instant) = chrono::NaiveDateTime::parse_from_str(value, format) {
                        return Ok(instant.and_utc().timestamp() as f64);
                    }
                }
                if let Ok(date) = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d") {
                    return Ok(date
                        .and_hms_opt(0, 0, 0)
                        .expect("midnight is valid")
                        .and_utc()
                        .timestamp() as f64);
                }
                anyhow::bail!(
                    "invalid time filter {value:?}; use a duration like 5h/2d or an ISO timestamp"
                );
            };
            let has_workspace_filter = workspace
                .as_deref()
                .is_some_and(|workspace| !workspace.trim().is_empty());
            let filters = hermes_sqlite::SessionFilters {
                min_messages,
                max_messages,
                min_tokens,
                max_tokens,
                min_cost,
                max_cost,
                min_tool_calls,
                max_tool_calls,
                newer_than: newer_than.as_deref().map(parse_time).transpose()?,
                before: before.as_deref().map(parse_time).transpose()?,
                after: after.as_deref().map(parse_time).transpose()?,
                end_reason,
                cwd,
                model,
                provider,
                user,
                chat_id,
                chat_type,
                branch,
                include_archived: false,
            };
            let entries = tokio::task::spawn_blocking(move || {
                hermes_sqlite::list_sessions_filtered(
                    &root,
                    limit,
                    all,
                    source.as_deref(),
                    title.as_deref(),
                    workspace.as_deref(),
                    &filters,
                )
            })
            .await?
            .map_err(anyhow::Error::from_boxed)
            .context("list profile sessions")?;
            if entries.is_empty() {
                println!("No sessions found.");
            } else {
                let has_workspace =
                    has_workspace_filter || entries.iter().any(|entry| entry.workspace.is_some());
                if has_workspace {
                    println!(
                        "{:<34} {:>7}  {:<12} {:<13} {:<16} Title",
                        "ID", "Messages", "Source", "Last Active", "Workspace"
                    );
                    println!("{}", "─".repeat(126));
                } else {
                    println!(
                        "{:<34} {:>7}  {:<12} {:<13} Title",
                        "ID", "Messages", "Source", "Last Active"
                    );
                    println!("{}", "─".repeat(110));
                }
                for entry in entries {
                    let id = entry.session_id.escape_debug().to_string();
                    let source = entry
                        .source
                        .as_deref()
                        .unwrap_or("—")
                        .escape_debug()
                        .to_string();
                    let label = entry
                        .title
                        .as_deref()
                        .or(entry.preview.as_deref())
                        .unwrap_or("—");
                    let title = label
                        .chars()
                        .take(48)
                        .collect::<String>()
                        .escape_debug()
                        .to_string();
                    let last_active = relative_time(entry.last_active);
                    if has_workspace {
                        let workspace = entry
                            .workspace
                            .as_deref()
                            .map(|workspace| {
                                workspace
                                    .trim_end_matches(['/', '\\'])
                                    .rsplit(['/', '\\'])
                                    .next()
                                    .unwrap_or(workspace)
                            })
                            .unwrap_or("—");
                        let workspace = workspace.chars().take(16).collect::<String>();
                        println!(
                            "{:<34} {:>7}  {:<12} {:<13} {:<16} {}",
                            id, entry.message_count, source, last_active, workspace, title
                        );
                    } else {
                        println!(
                            "{:<34} {:>7}  {:<12} {:<13} {}",
                            id, entry.message_count, source, last_active, title
                        );
                    }
                }
            }
        }
        Action::Sessions {
            action: SessionsAction::Delete { session_id, yes },
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let resolved = hermes_sqlite::lookup_session_target(&root, &session_id)
                .map_err(anyhow::Error::from_boxed)
                .context("resolve session")?;
            let resolved = match resolved {
                hermes_sqlite::SessionTargetLookup::Resolved(id) => id,
                hermes_sqlite::SessionTargetLookup::NotFound => {
                    anyhow::bail!("session not found: {session_id}")
                }
                hermes_sqlite::SessionTargetLookup::AmbiguousPrefix => {
                    anyhow::bail!("session id prefix is ambiguous: {session_id}")
                }
            };
            let id: SessionId = resolved.parse().context("parse session id")?;
            let session = SqliteSession::open(root.clone(), id, true)
                .await
                .map_err(anyhow::Error::from_boxed)
                .context("open session")?;
            let pinned = session.pinned().await.map_err(anyhow::Error::from_boxed)?;
            let note = if pinned {
                " (this session is PINNED)"
            } else {
                ""
            };
            if !yes {
                print!("Delete session '{resolved}'{note} and all its messages? [y/N] ");
                io::stdout().flush()?;
                let mut answer = String::new();
                io::stdin().read_line(&mut answer)?;
                if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
                    println!("Aborted.");
                    return Ok(());
                }
            } else if pinned {
                println!("Warning: deleting a pinned session '{resolved}'.");
            }
            session.delete().await.map_err(anyhow::Error::from_boxed)?;
            println!("Deleted session '{resolved}'.");
        }
        Action::Sessions {
            action: SessionsAction::Rename { session_id, title },
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let resolved = hermes_sqlite::lookup_session_target(&root, &session_id)
                .map_err(anyhow::Error::from_boxed)
                .context("resolve session")?;
            let resolved = match resolved {
                hermes_sqlite::SessionTargetLookup::Resolved(id) => id,
                hermes_sqlite::SessionTargetLookup::NotFound => {
                    anyhow::bail!("session not found: {session_id}")
                }
                hermes_sqlite::SessionTargetLookup::AmbiguousPrefix => {
                    anyhow::bail!("session id prefix is ambiguous: {session_id}")
                }
            };
            let title = title.join(" ");
            let title: String = title
                .chars()
                .map(|character| {
                    if character.is_control() {
                        ' '
                    } else {
                        character
                    }
                })
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            anyhow::ensure!(!title.is_empty(), "the new title must be non-empty text");
            anyhow::ensure!(
                title.chars().count() <= 120,
                "the new title must be at most 120 characters"
            );
            let id: SessionId = resolved.parse().context("parse session id")?;
            let session = SqliteSession::open(root.clone(), id, true)
                .await
                .map_err(anyhow::Error::from_boxed)
                .context("open session")?;
            if let Some(owner) = session
                .set_title(title.clone())
                .await
                .map_err(anyhow::Error::from_boxed)?
            {
                anyhow::bail!("title '{title}' is already used by session '{owner}'");
            }
            println!("Renamed session '{resolved}' to '{title}'.");
        }
        Action::Sessions {
            action: SessionsAction::Pin { session_ids },
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let mut failures = 0;
            for session_id in session_ids {
                match hermes_sqlite::lookup_session_target(&root, &session_id)
                    .map_err(anyhow::Error::from_boxed)
                    .context("resolve session")?
                {
                    hermes_sqlite::SessionTargetLookup::Resolved(resolved) => {
                        let id: SessionId = resolved.parse().context("parse session id")?;
                        let session = SqliteSession::open(root.clone(), id, true)
                            .await
                            .map_err(anyhow::Error::from_boxed)
                            .context("open session")?;
                        session
                            .set_pinned(true)
                            .await
                            .map_err(anyhow::Error::from_boxed)?;
                        let title = session.title().await.map_err(anyhow::Error::from_boxed)?;
                        match title {
                            Some(title) => {
                                println!("Pinned session '{resolved}'.  ({title})")
                            }
                            None => println!("Pinned session '{resolved}'."),
                        }
                    }
                    hermes_sqlite::SessionTargetLookup::NotFound => {
                        eprintln!("Error: session not found: {session_id}");
                        failures += 1;
                    }
                    hermes_sqlite::SessionTargetLookup::AmbiguousPrefix => {
                        eprintln!("Error: session id prefix is ambiguous: {session_id}");
                        failures += 1;
                    }
                }
            }
            if failures > 0 {
                std::process::exit(1);
            }
        }
        Action::Sessions {
            action: SessionsAction::Unpin { session_ids },
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let mut failures = 0;
            for session_id in session_ids {
                match hermes_sqlite::lookup_session_target(&root, &session_id)
                    .map_err(anyhow::Error::from_boxed)
                    .context("resolve session")?
                {
                    hermes_sqlite::SessionTargetLookup::Resolved(resolved) => {
                        let id: SessionId = resolved.parse().context("parse session id")?;
                        let session = SqliteSession::open(root.clone(), id, true)
                            .await
                            .map_err(anyhow::Error::from_boxed)
                            .context("open session")?;
                        session
                            .set_pinned(false)
                            .await
                            .map_err(anyhow::Error::from_boxed)?;
                        let title = session.title().await.map_err(anyhow::Error::from_boxed)?;
                        match title {
                            Some(title) => {
                                println!("Unpinned session '{resolved}'.  ({title})")
                            }
                            None => println!("Unpinned session '{resolved}'."),
                        }
                    }
                    hermes_sqlite::SessionTargetLookup::NotFound => {
                        eprintln!("Error: session not found: {session_id}");
                        failures += 1;
                    }
                    hermes_sqlite::SessionTargetLookup::AmbiguousPrefix => {
                        eprintln!("Error: session id prefix is ambiguous: {session_id}");
                        failures += 1;
                    }
                }
            }
            if failures > 0 {
                std::process::exit(1);
            }
        }
        Action::Sessions {
            action:
                SessionsAction::Archive {
                    older_than,
                    source,
                    title,
                    dry_run,
                    yes,
                },
        } => {
            let seconds = parse_age_seconds(&older_than)?;
            let root = profiles.select(cli.profile.as_deref())?;
            let cutoff = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |elapsed| elapsed.as_secs_f64())
                - seconds;
            let list_root = root.clone();
            let entries = tokio::task::spawn_blocking(move || {
                hermes_sqlite::list_sessions(
                    &list_root,
                    100_000,
                    true,
                    source.as_deref(),
                    title.as_deref(),
                    None,
                )
            })
            .await?
            .map_err(anyhow::Error::from_boxed)
            .context("list profile sessions")?;
            let candidates = entries
                .iter()
                .filter(|entry| entry.last_active > 0.0 && entry.last_active < cutoff)
                .filter(|entry| !entry.pinned)
                .collect::<Vec<_>>();
            if candidates.is_empty() {
                println!("No sessions older than {older_than}.");
                return Ok(());
            }
            println!("{} session(s) older than {older_than}:", candidates.len());
            for entry in &candidates {
                println!(
                    "  {}  {}",
                    entry.session_id,
                    entry.title.as_deref().unwrap_or("—")
                );
            }
            if dry_run {
                println!("Dry run — nothing archived.");
                return Ok(());
            }
            if !yes {
                print!("Archive {} session(s)? [y/N] ", candidates.len());
                io::stdout().flush()?;
                let mut answer = String::new();
                io::stdin().read_line(&mut answer)?;
                if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
                    println!("Aborted.");
                    return Ok(());
                }
            }
            let mut archived = 0;
            for entry in &candidates {
                let id: SessionId = entry.session_id.parse().context("parse session id")?;
                let session = SqliteSession::open(root.clone(), id, true)
                    .await
                    .map_err(anyhow::Error::from_boxed)
                    .with_context(|| format!("open session {}", entry.session_id))?;
                session
                    .set_archived(true)
                    .await
                    .map_err(anyhow::Error::from_boxed)?;
                archived += 1;
            }
            println!("Archived {archived} session(s).");
        }
        Action::Sessions {
            action:
                SessionsAction::Prune {
                    older_than,
                    source,
                    title,
                    dry_run,
                    yes,
                    include_pinned,
                    include_archived,
                    never_active,
                },
        } => {
            let seconds = parse_age_seconds(&older_than)?;
            let root = profiles.select(cli.profile.as_deref())?;
            let cutoff = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |elapsed| elapsed.as_secs_f64())
                - seconds;
            let list_root = root.clone();
            let entries = tokio::task::spawn_blocking(move || {
                hermes_sqlite::list_sessions_filtered(
                    &list_root,
                    100_000,
                    true,
                    source.as_deref(),
                    title.as_deref(),
                    None,
                    &hermes_sqlite::SessionFilters {
                        include_archived,
                        ..Default::default()
                    },
                )
            })
            .await?
            .map_err(anyhow::Error::from_boxed)
            .context("list profile sessions")?;
            let candidates = entries
                .iter()
                .filter(|entry| entry.last_active > 0.0 && entry.last_active < cutoff)
                .filter(|entry| include_pinned || !entry.pinned)
                .filter(|entry| include_archived || !entry.archived)
                .filter(|entry| {
                    !never_active
                        || (entry.message_count == 0
                            && entry
                                .title
                                .as_deref()
                                .is_none_or(|title| title.trim().is_empty()))
                })
                .collect::<Vec<_>>();
            let pinned_skipped = entries
                .iter()
                .filter(|entry| entry.last_active > 0.0 && entry.last_active < cutoff)
                .filter(|entry| entry.pinned && !include_pinned)
                .count();
            if candidates.is_empty() {
                println!("No sessions older than {older_than}.");
                return Ok(());
            }
            println!("{} session(s) older than {older_than}:", candidates.len());
            for entry in &candidates {
                println!(
                    "  {}  {}",
                    entry.session_id,
                    entry.title.as_deref().unwrap_or("—")
                );
            }
            if pinned_skipped > 0 {
                println!(
                    "Note: {pinned_skipped} pinned session(s) match but are spared; pass --include-pinned to delete them."
                );
            }
            if dry_run {
                println!("Dry run — nothing deleted.");
                return Ok(());
            }
            if !yes {
                print!("Delete {} session(s)? [y/N] ", candidates.len());
                io::stdout().flush()?;
                let mut answer = String::new();
                io::stdin().read_line(&mut answer)?;
                if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
                    println!("Aborted.");
                    return Ok(());
                }
            }
            let mut deleted = 0;
            for entry in &candidates {
                if entry.message_count == 0 {
                    hermes_sqlite::delete_session_records(&root, &entry.session_id)
                        .map_err(anyhow::Error::from_boxed)?;
                } else {
                    let id: SessionId = entry.session_id.parse().context("parse session id")?;
                    let session = SqliteSession::open(root.clone(), id, true)
                        .await
                        .map_err(anyhow::Error::from_boxed)
                        .with_context(|| format!("open session {}", entry.session_id))?;
                    session.delete().await.map_err(anyhow::Error::from_boxed)?;
                }
                deleted += 1;
            }
            println!("Deleted {deleted} session(s).");
        }
        Action::Sessions {
            action: SessionsAction::SetJournalMode { mode, db, force },
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let path = db.unwrap_or_else(|| root.join("sessions.sqlite3"));
            if force {
                println!(
                    "Note: the full holder scan is not ported; --force skips the sidecar check."
                );
            }
            let actual = tokio::task::spawn_blocking(move || {
                hermes_sqlite::set_journal_mode(&path, &mode, force)
            })
            .await?
            .map_err(anyhow::Error::from_boxed)
            .context("convert journal mode")?;
            println!("Journal mode: {actual}");
        }
        Action::Sessions {
            action: SessionsAction::CleanMarkers { dry_run, no_backup },
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let report = tokio::task::spawn_blocking(move || {
                hermes_sqlite::clean_stale_tool_call_markers(&root, dry_run, !no_backup)
            })
            .await?
            .map_err(anyhow::Error::from_boxed)
            .context("clean stale tool-call markers")?;
            if report.rows_affected == 0 {
                println!("No affected rows found — nothing to clean.");
            } else if report.dry_run {
                println!(
                    "Would clear {} row(s): ids {:?}",
                    report.rows_affected, report.row_ids
                );
            } else {
                if let Some(path) = &report.backup_path {
                    println!("  backup: {path}");
                }
                println!("Cleared {} row(s).", report.rows_affected);
            }
        }
        Action::Sessions {
            action:
                SessionsAction::Repair {
                    check_only,
                    no_backup,
                },
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let path = root.join("sessions.sqlite3");
            if !path.is_file() {
                println!(
                    "No session database at {} (nothing to repair).",
                    path.display()
                );
                return Ok(());
            }
            let check_path = path.clone();
            let health = tokio::task::spawn_blocking(move || {
                hermes_sqlite::session_store_health(&check_path)
            })
            .await?
            .map_err(anyhow::Error::from_boxed)
            .context("check session store health")?;
            match health {
                None => println!("✓ {} opens cleanly — no repair needed.", path.display()),
                Some(reason) => {
                    println!("✗ {} does not open cleanly: {reason}", path.display());
                    if check_only {
                        std::process::exit(1);
                    }
                    let backup = if no_backup {
                        None
                    } else {
                        let stamp = chrono::Local::now().format("%Y%m%d%H%M%S");
                        let backup = path.with_file_name(format!("sessions.sqlite3.bak-{stamp}"));
                        std::fs::copy(&path, &backup)
                            .with_context(|| format!("back up {}", path.display()))?;
                        for suffix in ["-wal", "-shm", "-journal"] {
                            let sidecar =
                                std::path::PathBuf::from(format!("{}{suffix}", path.display()));
                            if sidecar.is_file() {
                                std::fs::copy(
                                    &sidecar,
                                    std::path::PathBuf::from(format!(
                                        "{}{suffix}",
                                        backup.display()
                                    )),
                                )?;
                            }
                        }
                        Some(backup)
                    };

                    let initialize_path = path.clone();
                    let initialized = tokio::task::spawn_blocking(move || {
                        hermes_sqlite::initialize_session_store(&initialize_path)
                    })
                    .await?
                    .is_ok();
                    if initialized {
                        let health_path = path.clone();
                        let health = tokio::task::spawn_blocking(move || {
                            hermes_sqlite::session_store_health(&health_path)
                        })
                        .await?
                        .map_err(anyhow::Error::from_boxed)
                        .context("check repaired session store health")?;
                        if health.is_none() {
                            println!("✓ Repaired the session-store schema.");
                            if let Some(backup) = &backup {
                                println!("  backup: {}", backup.display());
                            }
                            return Ok(());
                        }
                    }

                    let repaired = root.join("sessions.sqlite3.repaired");
                    if repaired.exists() {
                        std::fs::remove_file(&repaired)?;
                    }
                    let source_path = path.clone();
                    let output_path = repaired.clone();
                    let rebuild = tokio::task::spawn_blocking(move || {
                        hermes_sqlite::recover_session_database(&source_path, &output_path)
                    })
                    .await?
                    .map_err(anyhow::Error::from_boxed);
                    let rebuild = match rebuild {
                        Ok(report) => report,
                        Err(error) => {
                            println!("✗ Could not rebuild the session store: {error}");
                            if let Some(backup) = &backup {
                                println!("  backup: {}", backup.display());
                            }
                            std::process::exit(1);
                        }
                    };
                    for suffix in ["-wal", "-shm", "-journal"] {
                        let sidecar =
                            std::path::PathBuf::from(format!("{}{suffix}", path.display()));
                        let _ = std::fs::remove_file(sidecar);
                    }
                    std::fs::rename(&repaired, &path)
                        .with_context(|| format!("replace {}", path.display()))?;
                    let health_path = path.clone();
                    let health = tokio::task::spawn_blocking(move || {
                        hermes_sqlite::session_store_health(&health_path)
                    })
                    .await?
                    .map_err(anyhow::Error::from_boxed)
                    .context("check rebuilt session store health")?;
                    if let Some(reason) = health {
                        anyhow::bail!(
                            "rebuilt session store still does not open cleanly: {reason}"
                        );
                    }
                    println!(
                        "✓ Rebuilt canonical session data ({} tables, {} rows).",
                        rebuild.tables.len(),
                        rebuild.tables.iter().map(|(_, count)| *count).sum::<u64>()
                    );
                    if let Some(backup) = &backup {
                        println!("  backup: {}", backup.display());
                    }
                }
            }
        }
        Action::Sessions {
            action: SessionsAction::RetitleSkills { apply, limit },
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            if !sessions_retitle::run(&root, apply, limit).await? {
                std::process::exit(1);
            }
        }
        Action::Sessions {
            action:
                SessionsAction::Recover {
                    source,
                    output,
                    inspect_only,
                    work_dir,
                    chunk_size,
                    allow_partial,
                    report,
                },
        } => {
            let _ = (work_dir, chunk_size);
            if inspect_only && output.is_some() {
                println!("Error: --output cannot be used with --inspect-only.");
                std::process::exit(2);
            }
            if inspect_only && allow_partial {
                println!("Error: --allow-partial cannot be used with --inspect-only.");
                std::process::exit(2);
            }
            if !inspect_only && output.is_none() {
                println!("Error: --output is required unless --inspect-only is used.");
                std::process::exit(2);
            }
            if !inspect_only && allow_partial {
                println!("Error: salvage (--allow-partial) is not ported; re-run without it.");
                std::process::exit(1);
            }
            if let Some(path) = &report
                && path.exists()
            {
                println!(
                    "Error: refusing to overwrite existing report: {}",
                    path.display()
                );
                std::process::exit(2);
            }
            let payload = if inspect_only {
                let inspection_path = source.clone();
                let inspection = tokio::task::spawn_blocking(move || {
                    hermes_sqlite::inspect_session_database(&inspection_path)
                })
                .await?
                .map_err(anyhow::Error::from_boxed)
                .context("inspect session database")?;
                let tables = inspection
                    .tables
                    .iter()
                    .map(|(table, count)| (table.clone(), serde_json::json!(count)))
                    .collect::<serde_json::Map<_, _>>();
                let payload = serde_json::json!({
                    "operation": "inspect",
                    "source": source.display().to_string(),
                    "recoverable": inspection.recoverable,
                    "error": inspection.error,
                    "tables": tables,
                });
                if !inspection.recoverable {
                    if let Some(path) = report {
                        std::fs::write(&path, serde_json::to_string_pretty(&payload)? + "\n")?;
                        println!("Recovery report: {}", path.display());
                    } else {
                        println!("{}", serde_json::to_string_pretty(&payload)?);
                    }
                    std::process::exit(1);
                }
                payload
            } else {
                let output_path = output.expect("output is present for rebuild");
                if output_path.exists() {
                    println!(
                        "Error: refusing to overwrite existing database: {}",
                        output_path.display()
                    );
                    std::process::exit(2);
                }
                println!("Recovering canonical session data into a new database\u{2026}");
                let source_path = source.clone();
                let rebuild_output = output_path.clone();
                let rebuild = tokio::task::spawn_blocking(move || {
                    hermes_sqlite::recover_session_database(&source_path, &rebuild_output)
                })
                .await?
                .map_err(anyhow::Error::from_boxed)
                .context("rebuild session database")?;
                let tables = rebuild
                    .tables
                    .iter()
                    .map(|(table, count)| (table.clone(), serde_json::json!(count)))
                    .collect::<serde_json::Map<_, _>>();
                serde_json::json!({
                    "operation": "recover",
                    "source": rebuild.source,
                    "output": rebuild.output,
                    "recoverable": true,
                    "tables": tables,
                })
            };
            if let Some(path) = report {
                std::fs::write(&path, serde_json::to_string_pretty(&payload)? + "\n")?;
                println!("Recovery report: {}", path.display());
            } else {
                println!("{}", serde_json::to_string_pretty(&payload)?);
            }
        }
        Action::Sessions {
            action:
                SessionsAction::RepairPrompts {
                    apply,
                    json,
                    session_id,
                },
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            if !sessions_repair_prompts::run(&root, session_id, apply, json).await? {
                std::process::exit(1);
            }
        }
        Action::Sessions {
            action: SessionsAction::OptimizeStorage { no_vacuum, yes },
        } => {
            let _ = (no_vacuum, yes);
            let root = profiles.select(cli.profile.as_deref())?;
            let path = root.join("sessions.sqlite3");
            if !path.is_file() {
                println!("Session database not found: {}", path.display());
                std::process::exit(1);
            }
            let compact_path = path.clone();
            let compact = tokio::task::spawn_blocking(move || {
                hermes_sqlite::fts_storage_compact(&compact_path)
            })
            .await?
            .map_err(anyhow::Error::from_boxed)
            .context("check search-index storage")?;
            if compact {
                println!("Search index is already on the compact layout \u{2014} nothing to do.");
            } else {
                println!(
                    "FTS storage optimization is not ported; run `hermes sessions optimize` to reclaim space."
                );
                std::process::exit(1);
            }
        }
        Action::Sessions {
            action: SessionsAction::Optimize,
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            tokio::task::spawn_blocking(move || hermes_sqlite::optimize_session_store(&root))
                .await?
                .map_err(anyhow::Error::from_boxed)
                .context("optimize session store")?;
            println!("Session store optimized.");
        }
        Action::Sessions {
            action: SessionsAction::Pinned { json },
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let entries = tokio::task::spawn_blocking(move || {
                hermes_sqlite::list_sessions_filtered(
                    &root,
                    100_000,
                    true,
                    None,
                    None,
                    None,
                    &hermes_sqlite::SessionFilters {
                        include_archived: true,
                        ..Default::default()
                    },
                )
            })
            .await?
            .map_err(anyhow::Error::from_boxed)
            .context("list profile sessions")?;
            let pinned = entries
                .into_iter()
                .filter(|entry| entry.pinned)
                .collect::<Vec<_>>();
            if json {
                let rows = pinned
                    .iter()
                    .map(|entry| {
                        serde_json::json!({
                            "id": entry.session_id,
                            "title": entry.title,
                            "source": entry.source,
                            "last_active": entry.last_active,
                            "message_count": entry.message_count
                        })
                    })
                    .collect::<Vec<_>>();
                println!("{}", serde_json::to_string_pretty(&rows)?);
            } else if pinned.is_empty() {
                println!(
                    "No pinned sessions. Pin one with: hermes sessions pin --session-id <session_id>"
                );
            } else {
                println!("{:<32} {:<13} {:<9} ID", "Title", "Last Active", "Src");
                println!("{}", "─".repeat(100));
                for entry in pinned {
                    let title = entry.title.as_deref().unwrap_or("—");
                    let title: String = title.chars().take(30).collect();
                    let source = entry.source.as_deref().unwrap_or("-");
                    let active = if entry.last_active > 0.0 {
                        chrono::DateTime::from_timestamp(entry.last_active as i64, 0)
                            .map(|value| value.format("%Y-%m-%d %H:%M").to_string())
                            .unwrap_or_else(|| "—".to_owned())
                    } else {
                        "—".to_owned()
                    };
                    println!("{title:<32} {active:<13} {source:<9} {}", entry.session_id);
                }
            }
        }
        Action::Sessions {
            action: SessionsAction::Import { from_source, path },
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let had_path = path.is_some();
            let imported = sessions_import::run(&root, from_source, path).await?;
            if imported.is_none() && had_path {
                std::process::exit(1);
            }
        }
        Action::Sessions {
            action:
                SessionsAction::Export {
                    session_id,
                    older_than,
                    newer_than,
                    before,
                    after,
                    source,
                    title,
                    dry_run,
                    delete_after_verified,
                    yes,
                    force,
                    format,
                    output,
                    redact,
                    only,
                },
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let Some(session_id) = session_id else {
                anyhow::ensure!(
                    matches!(format, ExportFormat::Md | ExportFormat::Qmd),
                    "bulk export requires --session-id for --format {}",
                    format.name()
                );
                anyhow::ensure!(only.is_none(), "--only is not supported for a bulk export");
                anyhow::ensure!(
                    !delete_after_verified,
                    "--delete-after-verified is only supported with --session-id"
                );
                anyhow::ensure!(
                    older_than.is_some()
                        || newer_than.is_some()
                        || before.is_some()
                        || after.is_some()
                        || source.is_some()
                        || title.is_some(),
                    "Refusing bulk export without a filter. Pass --session-id or at least one filter (e.g. --older-than 90, --source telegram)."
                );
                anyhow::ensure!(
                    output.as_deref() != Some(std::path::Path::new("-")),
                    "Markdown/QMD export writes files; stdout (-) is only supported with --format jsonl"
                );
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0.0, |elapsed| elapsed.as_secs_f64());
                let older_cutoff = match older_than.as_deref() {
                    Some(value) => Some(now - parse_age_seconds(value)?),
                    None => None,
                };
                let mut filters = hermes_sqlite::SessionFilters::default();
                if let Some(value) = newer_than.as_deref() {
                    filters.newer_than = Some(parse_point_in_time(value, "--newer-than")?);
                }
                if let Some(value) = before.as_deref() {
                    filters.before = Some(parse_point_in_time(value, "--before")?);
                }
                if let Some(value) = after.as_deref() {
                    filters.after = Some(parse_point_in_time(value, "--after")?);
                }
                let list_root = root.clone();
                let entries = tokio::task::spawn_blocking(move || {
                    hermes_sqlite::list_sessions_filtered(
                        &list_root,
                        200,
                        true,
                        source.as_deref(),
                        title.as_deref(),
                        None,
                        &filters,
                    )
                })
                .await?
                .map_err(anyhow::Error::from_boxed)
                .context("list profile sessions")?;
                let candidates = entries
                    .iter()
                    .filter(|entry| entry.last_active > 0.0)
                    .filter(|entry| older_cutoff.is_none_or(|cutoff| entry.last_active < cutoff))
                    .collect::<Vec<_>>();
                if dry_run {
                    println!("Would export {} session(s).", candidates.len());
                    for entry in candidates.iter().take(100) {
                        println!(
                            "  {}  {}",
                            entry.session_id,
                            entry.source.as_deref().unwrap_or("")
                        );
                    }
                    return Ok(());
                }
                let output_dir = output
                    .clone()
                    .unwrap_or_else(|| root.join("sessions/exports"));
                std::fs::create_dir_all(&output_dir)?;
                let mut exported = 0usize;
                for entry in candidates {
                    let id: SessionId = entry.session_id.parse().context("parse session id")?;
                    let path = output_dir.join(format!(
                        "{}.{}",
                        export_file_stem(id.as_str()),
                        format.extension()
                    ));
                    if path.exists() && !force {
                        println!("Skipping existing export: {}", path.display());
                        continue;
                    }
                    let session = SqliteSession::open(root.clone(), id.clone(), true)
                        .await
                        .map_err(anyhow::Error::from_boxed)
                        .context("open session")?;
                    let messages = session.load().await.map_err(anyhow::Error::from_boxed)?;
                    if messages.is_empty() {
                        continue;
                    }
                    let content = match format {
                        ExportFormat::Qmd => {
                            let metadata =
                                hermes_sqlite::session_export_metadata(root.clone(), id.clone())
                                    .await
                                    .map_err(anyhow::Error::from_boxed)
                                    .context("read session export metadata")?;
                            qmd_export::render(&messages, id.as_str(), metadata.as_ref(), redact)
                        }
                        ExportFormat::Md => {
                            let mut snapshot =
                                serde_json::json!({"id": id.as_str(), "messages": messages});
                            save_transcript::render(&mut snapshot, "md", redact)?
                        }
                        _ => unreachable!("bulk export is restricted to md/qmd"),
                    };
                    std::fs::write(&path, &content)?;
                    let digest = Sha256::digest(std::fs::read(&path)?);
                    let hex = digest
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>();
                    let manifest_entry = serde_json::json!({
                        "session_id": id.as_str(),
                        "lineage_session_ids": [id.as_str()],
                        "path": path.display().to_string(),
                        "format": format.name(),
                        "message_count": messages.len(),
                        "sha256": hex,
                        "exported_at": std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0.0, |elapsed| elapsed.as_secs_f64()),
                    });
                    let mut manifest = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(output_dir.join("manifest.jsonl"))?;
                    manifest.write_all(
                        format!("{}\n", serde_json::to_string(&manifest_entry)?).as_bytes(),
                    )?;
                    exported += 1;
                }
                println!("Exported {exported} session(s) to {}", output_dir.display());
                return Ok(());
            };
            if delete_after_verified {
                anyhow::ensure!(yes, "--delete-after-verified requires --yes");
                anyhow::ensure!(
                    matches!(format, ExportFormat::Qmd),
                    "--delete-after-verified is only ported for --format qmd"
                );
            }
            let resolved = hermes_sqlite::lookup_session_target(&root, &session_id)
                .map_err(anyhow::Error::from_boxed)
                .context("resolve session")?;
            let resolved = match resolved {
                hermes_sqlite::SessionTargetLookup::Resolved(id) => id,
                hermes_sqlite::SessionTargetLookup::NotFound => {
                    anyhow::bail!("session not found: {session_id}")
                }
                hermes_sqlite::SessionTargetLookup::AmbiguousPrefix => {
                    anyhow::bail!("session id prefix is ambiguous: {session_id}")
                }
            };
            let id: SessionId = resolved.parse().context("parse session id")?;
            let session = SqliteSession::open(root.clone(), id.clone(), true)
                .await
                .map_err(anyhow::Error::from_boxed)
                .context("open session")?;
            let to_stdout = output.as_deref() == Some(std::path::Path::new("-"));
            let path = output.unwrap_or_else(|| {
                root.join("sessions/exports").join(format!(
                    "{}.{}",
                    export_file_stem(id.as_str()),
                    format.extension()
                ))
            });
            if !to_stdout && let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            anyhow::ensure!(
                !(matches!(format, ExportFormat::Trace | ExportFormat::Qmd)
                    && only.as_deref() == Some("user-prompts")),
                "--only is not supported with --format trace or qmd"
            );
            if only.as_deref() == Some("user-prompts") {
                let messages = session.load().await.map_err(anyhow::Error::from_boxed)?;
                let mut records = Vec::new();
                let mut index = 0;
                for message in messages {
                    let value = serde_json::to_value(&message)?;
                    if value.get("role").and_then(serde_json::Value::as_str) != Some("user") {
                        continue;
                    }
                    index += 1;
                    let mut record = serde_json::json!({
                        "session_id": id.as_str(),
                        "index": index,
                        "created_at": null,
                        "role": "user",
                        "text": value.get("content").and_then(serde_json::Value::as_str).unwrap_or_default(),
                    });
                    if redact {
                        save_transcript::redact_value(&mut record);
                    }
                    records.push(record);
                }
                let prompts = records
                    .iter()
                    .map(|record| {
                        record
                            .get("text")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or_default()
                            .to_owned()
                    })
                    .collect::<Vec<_>>();
                let content = match format {
                    ExportFormat::Jsonl => records
                        .iter()
                        .map(serde_json::to_string)
                        .collect::<Result<Vec<_>, _>>()?
                        .into_iter()
                        .map(|line| format!("{line}\n"))
                        .collect::<String>(),
                    ExportFormat::Json => serde_json::to_string_pretty(&records)? + "\n",
                    ExportFormat::Md => {
                        save_transcript::render_prompts_markdown(id.as_str(), &prompts)
                    }
                    ExportFormat::Html => {
                        save_transcript::render_prompts_html(id.as_str(), &prompts)
                    }
                    ExportFormat::Qmd => unreachable!("--only is refused for qmd"),
                    ExportFormat::Trace => unreachable!("--only is refused for trace"),
                };
                if to_stdout {
                    print!("{content}");
                } else {
                    std::fs::write(&path, content)?;
                    println!("Exported {}", path.display());
                }
                return Ok(());
            }
            if format == ExportFormat::Qmd {
                anyhow::ensure!(only.is_none(), "--only is not supported with --format qmd");
                let metadata = hermes_sqlite::session_export_metadata(root.clone(), id.clone())
                    .await
                    .map_err(anyhow::Error::from_boxed)
                    .context("read session export metadata")?;
                let messages = session.load().await.map_err(anyhow::Error::from_boxed)?;
                if !to_stdout && path.exists() && !force {
                    anyhow::bail!(
                        "Export already exists: {}. Pass --force to overwrite.",
                        path.display()
                    );
                }
                let content = qmd_export::render(&messages, id.as_str(), metadata.as_ref(), redact);
                if to_stdout {
                    print!("{content}");
                } else {
                    std::fs::write(&path, &content)?;
                    println!("Exported {}", path.display());
                }
                if delete_after_verified {
                    qmd_export::verify(&content, id.as_str(), messages.len()).map_err(|reason| {
                        anyhow::anyhow!(
                            "Export verification failed; not deleting session '{resolved}': {reason}"
                        )
                    })?;
                    tokio::task::spawn_blocking({
                        let root = root.clone();
                        let session_id = resolved.clone();
                        move || hermes_sqlite::delete_session_records(&root, &session_id)
                    })
                    .await?
                    .map_err(anyhow::Error::from_boxed)
                    .context("delete exported session")?;
                    println!("Deleted exported session '{resolved}'.");
                }
                return Ok(());
            }
            if format == ExportFormat::Trace {
                anyhow::ensure!(
                    only.is_none(),
                    "--only is not supported with --format trace"
                );
                let messages = session.load().await.map_err(anyhow::Error::from_boxed)?;
                let metadata = hermes_sqlite::session_export_metadata(root.clone(), id.clone())
                    .await
                    .map_err(anyhow::Error::from_boxed)
                    .context("read session export metadata")?;
                let model = metadata
                    .as_ref()
                    .and_then(|metadata| metadata.model.as_deref())
                    .unwrap_or_default();
                let branch = metadata
                    .as_ref()
                    .and_then(|metadata| metadata.git_branch.as_deref())
                    .unwrap_or_default();
                let cwd = metadata
                    .as_ref()
                    .and_then(|metadata| metadata.cwd.as_deref())
                    .unwrap_or_default();
                let content =
                    trace_export::render(&messages, id.as_str(), true, model, branch, cwd);
                anyhow::ensure!(
                    !content.is_empty(),
                    "session {resolved} has no transcript to export"
                );
                if to_stdout {
                    print!("{content}");
                } else {
                    std::fs::write(&path, content)?;
                    println!("Exported {}", path.display());
                }
                return Ok(());
            }
            if format == ExportFormat::Jsonl {
                let messages = session.load().await.map_err(anyhow::Error::from_boxed)?;
                let mut line = serde_json::json!({"id": id.as_str(), "messages": messages});
                if redact {
                    save_transcript::redact_value(&mut line);
                }
                if to_stdout {
                    println!("{line}");
                } else {
                    std::fs::write(&path, format!("{line}\n"))?;
                    println!("Exported {}", path.display());
                }
                return Ok(());
            }
            anyhow::ensure!(
                !to_stdout,
                "--output - is only ported for jsonl or --only user-prompts"
            );
            if matches!(format, ExportFormat::Md | ExportFormat::Qmd) && path.exists() && !force {
                anyhow::bail!(
                    "Export already exists: {}. Pass --force to overwrite.",
                    path.display()
                );
            }
            let messages = session.load().await.map_err(anyhow::Error::from_boxed)?;
            let content = match format {
                ExportFormat::Qmd => {
                    let metadata = hermes_sqlite::session_export_metadata(root.clone(), id.clone())
                        .await
                        .map_err(anyhow::Error::from_boxed)
                        .context("read session export metadata")?;
                    qmd_export::render(&messages, id.as_str(), metadata.as_ref(), redact)
                }
                ExportFormat::Md => {
                    let metadata = hermes_sqlite::session_export_metadata(root.clone(), id.clone())
                        .await
                        .map_err(anyhow::Error::from_boxed)
                        .context("read session export metadata")?;
                    qmd_export::render(&messages, id.as_str(), metadata.as_ref(), redact)
                }
                ExportFormat::Json => {
                    let mut snapshot = serde_json::json!({"id": id.as_str(), "messages": messages});
                    save_transcript::render(&mut snapshot, "json", redact)?
                }
                ExportFormat::Html => {
                    let mut snapshot = serde_json::json!({"id": id.as_str(), "messages": messages});
                    save_transcript::render(&mut snapshot, "html", redact)?
                }
                ExportFormat::Jsonl | ExportFormat::Trace => unreachable!("handled above"),
            };
            std::fs::write(&path, content)?;
            println!("Exported {}", path.display());
        }
        Action::Sessions {
            action: SessionsAction::Stats,
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let stats = tokio::task::spawn_blocking(move || hermes_sqlite::session_stats(&root))
                .await?
                .map_err(anyhow::Error::from_boxed)
                .context("read profile session stats")?;
            println!("Total sessions: {}", stats.sessions);
            println!("Total messages: {}", stats.messages);
            for source in ["cli", "telegram", "discord", "whatsapp", "slack"] {
                if let Some((_, count)) = stats.sources.iter().find(|(name, _)| name == source)
                    && *count > 0
                {
                    println!("  {source}: {count} sessions");
                }
            }
            if stats.database_bytes > 0 {
                println!(
                    "Database size: {:.1} MB",
                    stats.database_bytes as f64 / 1024.0 / 1024.0
                );
            }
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
                ApprovalAction::Suggest {
                    apply,
                    json,
                    days,
                    min_count,
                    limit,
                    db,
                } => {
                    let code =
                        approvals_suggest::run(&root, db, apply, json, days, min_count, limit)?;
                    if code != 0 {
                        std::process::exit(code);
                    }
                }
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
                ApprovalAction::ImportAllowlist { source } => {
                    let text = std::fs::read_to_string(&source)
                        .with_context(|| format!("read {}", source.display()))?;
                    let entries = hermes_config::approval::parse_command_allowlist(&text)
                        .with_context(|| format!("invalid {}", source.display()))?;
                    let total = entries.len();
                    let added = open_grants
                        .await?
                        .import(
                            entries
                                .into_iter()
                                .map(|entry| ("command_allowlist".to_owned(), entry))
                                .collect(),
                        )
                        .await
                        .map_err(anyhow::Error::from_boxed)?;
                    let mut stdout = io::stdout().lock();
                    serde_json::to_writer(
                        &mut stdout,
                        &serde_json::json!({"success": true, "entries": total, "imported": added}),
                    )?;
                    writeln!(stdout)?;
                }
                ApprovalAction::Test {
                    env_type,
                    json,
                    command,
                } => {
                    if env_type != "local" {
                        println!(
                            "Note: non-local backend isolation is not ported; evaluating as local."
                        );
                    }
                    let command = command.join(" ");
                    match approvals_cmd::test(&root, &command, json)? {
                        approvals_cmd::Verdict::Allow(_) => {}
                        approvals_cmd::Verdict::Ask(_) => std::process::exit(2),
                        approvals_cmd::Verdict::Deny(_) => std::process::exit(3),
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
                ProfileAction::Info { profile_name } => {
                    profile_info::info(profiles.state_root(), &profile_name)?;
                }
                ProfileAction::Alias {
                    profile_name,
                    name,
                    remove,
                } => {
                    let root = profiles.state_root();
                    if remove {
                        profile_alias::remove(root, &profile_name, name.as_deref())?;
                    } else {
                        profile_alias::create(root, &profile_name, name.as_deref())?;
                    }
                }
                ProfileAction::Create {
                    name,
                    clone,
                    clone_all,
                    clone_from,
                    description,
                    no_skills,
                } => {
                    let clone_config = clone || clone_from.is_some();
                    anyhow::ensure!(
                        !(clone_config && no_skills),
                        "--clone and --no-skills cannot be combined; the clone copies the source profile's skills"
                    );
                    let path = if clone_all || clone_config {
                        let source = if let Some(from) = clone_from.as_deref() {
                            profiles.select(Some(from))?
                        } else {
                            profiles.select(cli.profile.as_deref())?
                        };
                        if clone_all {
                            profiles.create_cloned_all(&name, &source)?
                        } else {
                            profiles.create_cloned(&name, &source)?
                        }
                    } else {
                        profiles.create(&name)?
                    };
                    if let Some(description) = description {
                        profiles.set_description(&name, &description)?;
                    }
                    if no_skills {
                        std::fs::write(path.join(".no-bundled-skills"), b"")
                            .context("write the bundled-skill opt-out marker")?;
                        println!(
                            "No bundled skills will be seeded (delete .no-bundled-skills to opt back in)."
                        );
                    }
                    println!("{}", path.display());
                }
                ProfileAction::Use { name } => {
                    profiles.set_active(&name)?;
                    println!("Switched to: {name}");
                }
                ProfileAction::List => {
                    println!(
                        "\n {:<16} {:<28} {:<12} {:<12} Distribution",
                        "Profile", "Model", "Gateway", "Alias"
                    );
                    println!(
                        " {}    {}    {}    {}    {}",
                        "\u{2500}".repeat(15),
                        "\u{2500}".repeat(27),
                        "\u{2500}".repeat(11),
                        "\u{2500}".repeat(11),
                        "\u{2500}".repeat(20)
                    );
                    for (name, active) in profiles.list(cli.profile.as_deref())? {
                        let details = profiles.show_details(&name)?;
                        let source = crate::profiles::read_config(&details.path)?;
                        let config = hermes_config::document::merged_config(&source).ok();
                        let model = config
                            .as_ref()
                            .and_then(|config| {
                                hermes_config::document::get_path(config, "model.default")
                                    .ok()
                                    .flatten()
                                    .and_then(|value| value.as_str())
                                    .filter(|model| !model.trim().is_empty())
                                    .or_else(|| {
                                        hermes_config::document::get_path(config, "model")
                                            .ok()
                                            .flatten()
                                            .and_then(|value| value.as_str())
                                    })
                            })
                            .unwrap_or("");
                        let model = if model.trim().is_empty() {
                            "\u{2014}"
                        } else {
                            model
                        };
                        let display = profiles.read_display_name(&name)?;
                        let label = display
                            .map(|display| format!("{display} ({name})"))
                            .unwrap_or_else(|| name.clone());
                        let gateway = if hermes_config::gateway_pid::read(&details.path)
                            .is_some_and(|pid| hermes_config::gateway_pid::alive(&pid))
                        {
                            "running"
                        } else {
                            "stopped"
                        };
                        let alias = if name == "default" {
                            "\u{2014}".to_owned()
                        } else {
                            crate::profile_alias::alias_for_profile(&name)
                                .unwrap_or_else(|| "\u{2014}".to_owned())
                        };
                        let distribution = details.path.join("distribution.yaml");
                        let distribution = std::fs::read_to_string(&distribution)
                            .ok()
                            .and_then(|text| hermes_config::document::parse_document(&text).ok())
                            .and_then(|manifest| {
                                let name = hermes_config::document::get_path(&manifest, "name")
                                    .ok()
                                    .flatten()
                                    .and_then(serde_json::Value::as_str)
                                    .map(str::trim)
                                    .filter(|value| !value.is_empty())?;
                                let version =
                                    hermes_config::document::get_path(&manifest, "version")
                                        .ok()
                                        .flatten()
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("?");
                                Some(format!("{name}@{version}"))
                            })
                            .unwrap_or_else(|| "\u{2014}".to_owned());
                        println!(
                            "{} {:<15} {:<28} {:<12} {:<12} {}",
                            if active { "\u{25c6}" } else { " " },
                            label,
                            model,
                            gateway,
                            alias,
                            distribution
                        );
                    }
                    println!();
                }
                ProfileAction::Show { name } => show_profile(&profiles, &name)?,
                ProfileAction::Describe { name, text } => match text {
                    Some(text) => {
                        profiles.set_description(&name, &text)?;
                        println!("Description updated for '{name}'.");
                    }
                    None => match profiles.read_description(&name)? {
                        Some(description) => println!("{description}"),
                        None => println!("(no description set for '{name}')"),
                    },
                },
                ProfileAction::Rename { old_name, new_name } => {
                    if old_name.trim().eq_ignore_ascii_case("default") {
                        let display = profiles.set_display_name("default", &new_name)?;
                        println!(
                            "\u{2713} Display name set: {display} (canonical id remains 'default')"
                        );
                    } else {
                        let path = profiles.rename(&old_name, &new_name)?;
                        let had_alias =
                            profile_alias::remove_for_profile(&old_name).unwrap_or(false);
                        if had_alias {
                            profile_alias::create(profiles.state_root(), &new_name, None)?;
                        }
                        println!("Renamed profile '{old_name}' to '{new_name}'.");
                        println!("{}", path.display());
                    }
                }
                ProfileAction::Delete { name, yes } => {
                    if !yes {
                        print!("Type the profile name to delete '{name}': ");
                        io::stdout().flush()?;
                        let mut answer = String::new();
                        io::stdin().read_line(&mut answer)?;
                        if answer.trim() != name {
                            println!("Aborted.");
                            return Ok(());
                        }
                    }
                    profiles.delete(&name)?;
                    let _ = profile_alias::remove_for_profile(&name);
                    println!("Deleted profile '{name}'.");
                }
            }
        }
        Action::Gateway { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action {
                Some(GatewayAction::Status) => gateway_status::status(&root).await?,
                Some(GatewayAction::Start) => {
                    let code = gateway_status::start(
                        profiles.state_root(),
                        &root,
                        gateway::selected_profile_name(&root).as_deref(),
                    )?;
                    if code != 0 {
                        std::process::exit(code);
                    }
                }
                Some(GatewayAction::Restart) => {
                    let code = gateway_status::restart(
                        profiles.state_root(),
                        &root,
                        gateway::selected_profile_name(&root).as_deref(),
                    )?;
                    if code != 0 {
                        std::process::exit(code);
                    }
                }
                Some(GatewayAction::Stop) => {
                    let code = gateway_status::stop(&root).await?;
                    if code != 0 {
                        std::process::exit(code);
                    }
                }
                _ => {
                    let profile_name = gateway::selected_profile_name(&root);
                    gateway::run(profile_name.as_deref(), root).await?;
                }
            }
        }
        Action::Pause { reason } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let already = hermes_config::estop::is_engaged(&root);
            let path = hermes_config::estop::engage(&root, reason.as_deref());
            let state = hermes_config::estop::state(&root);
            let detail = state
                .as_ref()
                .and_then(|state| state.reason.as_deref())
                .map(|reason| format!(" \u{2014} reason: {reason}"))
                .unwrap_or_default();
            println!(
                "\u{23f8}\u{fe0f}  {}{detail}",
                if already {
                    "Still paused"
                } else {
                    "Hermes paused"
                }
            );
            println!("    sentinel: {}", path.display());
            println!(
                "    Cron dispatch and new gateway turns are on hold. In-flight work keeps running.\n    Run `hermes resume` to lift the pause."
            );
        }
        Action::Resume => {
            let root = profiles.select(cli.profile.as_deref())?;
            if hermes_config::estop::disengage(&root) {
                println!(
                    "\u{25b6}\u{fe0f}  Hermes resumed \u{2014} dispatch picks up on the next tick."
                );
            } else {
                println!(
                    "Hermes is not paused (no sentinel at {}).",
                    root.join("ESTOP").display()
                );
            }
        }
        Action::Webhook { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let code = match action {
                WebhookAction::Subscribe {
                    name,
                    prompt,
                    events,
                    description,
                    skills,
                    deliver,
                    deliver_chat_id,
                    secret,
                    signature,
                    route_profile,
                    deliver_only,
                    mirror_to_session,
                    script,
                    cron_job,
                } => webhook_cmd::subscribe(
                    &root,
                    &name,
                    &prompt,
                    &events,
                    &description,
                    &skills,
                    &deliver,
                    &deliver_chat_id,
                    &secret,
                    signature,
                    route_profile,
                    deliver_only,
                    mirror_to_session,
                    &script,
                    &cron_job,
                )?,
                WebhookAction::List => webhook_cmd::list(&root)?,
                WebhookAction::Remove { name } => webhook_cmd::remove(&root, &name)?,
                WebhookAction::Test { name, payload } => {
                    let _ = (name, payload);
                    println!("webhook test is not ported (the gateway has no webhook receiver)");
                    1
                }
            };
            if code != 0 {
                std::process::exit(code);
            }
        }
        Action::Cron { action } => match action {
            CronAction::Run {
                job,
                fixture,
                confirm_python_scheduler_stopped: _,
            } => {
                let root = profiles.select(cli.profile.as_deref())?;
                if let Some(reply) = hermes_config::estop::paused_reply(&root) {
                    println!("{reply}");
                    return Ok(());
                }
                cron_run::run(root, &job, fixture).await?;
            }
            CronAction::Tick {
                enable_scheduler_tick: _,
                confirm_python_scheduler_stopped: _,
                fixture,
                now,
                claim_ttl_seconds,
            } => {
                let root = profiles.select(cli.profile.as_deref())?;
                if let Some(reply) = hermes_config::estop::paused_reply(&root) {
                    println!("{reply}");
                    return Ok(());
                }
                let now = match now {
                    Some(value) => chrono::DateTime::parse_from_rfc3339(&value)
                        .context("--now must be RFC 3339 with an offset")?
                        .with_timezone(&chrono::Utc),
                    None => chrono::Utc::now(),
                };
                for line in cron_tick::tick(root, now, fixture, claim_ttl_seconds).await? {
                    println!("{line}");
                }
            }
            CronAction::Outcome { job, occurrence } => {
                let root = profiles.select(cli.profile.as_deref())?;
                cron_run::status(root, &job, occurrence.as_deref()).await?;
            }
            CronAction::Claim { job } => {
                let root = profiles.select(cli.profile.as_deref())?;
                cron_run::claim(root, &job).await?;
            }
            CronAction::Resolve {
                job,
                token,
                outcome,
                confirm_stopped: _,
            } => {
                let root = profiles.select(cli.profile.as_deref())?;
                cron_run::resolve(root, &job, &token, outcome).await?;
            }
            CronAction::Pause { job } => {
                let root = profiles.select(cli.profile.as_deref())?;
                cron_edit::pause(&root, &job)?;
            }
            CronAction::Resume { job, at, run_now } => {
                let root = profiles.select(cli.profile.as_deref())?;
                cron_edit::resume(&root, &job, at.as_deref(), run_now)?;
            }
            CronAction::Create {
                schedule,
                prompt,
                name,
                deliver,
                repeat,
                paused,
                paused_reason,
                timezone,
                grace_minutes,
                catch_up,
                no_catch_up,
                wrap_response,
                no_wrap_response,
                model,
                provider,
                base_url,
                pin,
                skill,
                script,
                no_agent,
                monitor_script,
                monitor_url,
                workdir,
                interpreter,
                continuity,
                failure_deliver,
                reasoning_effort,
            } => {
                anyhow::ensure!(
                    !(catch_up && no_catch_up),
                    "use only one of --catch-up or --no-catch-up"
                );
                anyhow::ensure!(
                    !(wrap_response && no_wrap_response),
                    "use only one of --wrap-response or --no-wrap-response"
                );
                let root = profiles.select(cli.profile.as_deref())?;
                cron_edit::create(
                    &root,
                    cron_edit::CreateRequest {
                        schedule,
                        prompt,
                        name,
                        deliver,
                        repeat,
                        paused,
                        paused_reason,
                        timezone,
                        grace_minutes,
                        catch_up: if catch_up {
                            Some(true)
                        } else if no_catch_up {
                            Some(false)
                        } else {
                            None
                        },
                        wrap_response: if wrap_response {
                            Some(true)
                        } else if no_wrap_response {
                            Some(false)
                        } else {
                            None
                        },
                        model,
                        provider,
                        base_url,
                        pinned: pin,
                        skills: skill,
                        script,
                        no_agent,
                        monitor_script,
                        monitor_url,
                        workdir,
                        interpreter,
                        continuity,
                        failure_deliver,
                        reasoning_effort,
                    },
                )?;
            }
            CronAction::Edit {
                job,
                schedule,
                prompt,
                name,
                deliver,
                repeat,
                timezone,
                grace_minutes,
                catch_up,
                no_catch_up,
                wrap_response,
                no_wrap_response,
                model,
                provider,
                base_url,
                pin,
                unpin,
                skill,
                add_skill,
                remove_skill,
                clear_skills,
                script,
                no_agent,
                agent,
                monitor_script,
                monitor_url,
                workdir,
                interpreter,
                continuity,
                no_continuity,
                failure_deliver,
                reasoning_effort,
            } => {
                anyhow::ensure!(
                    !(catch_up && no_catch_up),
                    "use only one of --catch-up or --no-catch-up"
                );
                anyhow::ensure!(
                    !(wrap_response && no_wrap_response),
                    "use only one of --wrap-response or --no-wrap-response"
                );
                anyhow::ensure!(!(pin && unpin), "use only one of --pin or --unpin");
                anyhow::ensure!(
                    !(no_agent && agent),
                    "use only one of --no-agent or --agent"
                );
                anyhow::ensure!(
                    !(continuity && no_continuity),
                    "use only one of --continuity or --no-continuity"
                );
                let root = profiles.select(cli.profile.as_deref())?;
                cron_edit::edit(
                    &root,
                    cron_edit::EditRequest {
                        job,
                        schedule,
                        prompt,
                        name,
                        deliver,
                        repeat,
                        timezone,
                        grace_minutes,
                        catch_up: if catch_up {
                            Some(true)
                        } else if no_catch_up {
                            Some(false)
                        } else {
                            None
                        },
                        wrap_response: if wrap_response {
                            Some(true)
                        } else if no_wrap_response {
                            Some(false)
                        } else {
                            None
                        },
                        model,
                        provider,
                        base_url,
                        pinned: if pin {
                            Some(true)
                        } else if unpin {
                            Some(false)
                        } else {
                            None
                        },
                        skills: if skill.is_empty() { None } else { Some(skill) },
                        add_skills: add_skill,
                        remove_skills: remove_skill,
                        clear_skills,
                        script,
                        no_agent: if no_agent {
                            Some(true)
                        } else if agent {
                            Some(false)
                        } else {
                            None
                        },
                        monitor_script,
                        monitor_url,
                        workdir,
                        interpreter,
                        continuity: if continuity {
                            Some(true)
                        } else if no_continuity {
                            Some(false)
                        } else {
                            None
                        },
                        failure_deliver,
                        reasoning_effort,
                    },
                )?;
            }
            CronAction::Remove { job } => {
                let root = profiles.select(cli.profile.as_deref())?;
                cron_edit::remove(&root, &job)?;
            }
            CronAction::Enable { job } => {
                let root = profiles.select(cli.profile.as_deref())?;
                cron_edit::set_enabled(&root, &job, true)?;
            }
            CronAction::Disable { job } => {
                let root = profiles.select(cli.profile.as_deref())?;
                cron_edit::set_enabled(&root, &job, false)?;
            }
            CronAction::List { all, json } => {
                let root = profiles.select(cli.profile.as_deref())?;
                cron_list::list(&root, all, json)?;
            }
            CronAction::Notepad {
                job_id,
                notepad_action,
                key,
                value,
            } => {
                let root = profiles.select(cli.profile.as_deref())?;
                if !cron_notepad_cmd::run(
                    &root,
                    &job_id,
                    notepad_action,
                    key.as_deref(),
                    value.as_deref(),
                )? {
                    std::process::exit(1);
                }
            }
            CronAction::Incidents {
                action,
                state,
                json,
            } => {
                let root = profiles.select(cli.profile.as_deref())?;
                match action {
                    Some(IncidentAction::Ack { id }) => {
                        let root_for_ack = root.clone();
                        let ack_id = id.clone();
                        let acked = tokio::task::spawn_blocking(move || {
                            hermes_sqlite::ack_incident(&root_for_ack, &ack_id)
                        })
                        .await?
                        .map_err(anyhow::Error::from_boxed)
                        .context("acknowledge cron incident")?;
                        if acked {
                            println!("✓ Incident {id} acknowledged (closed).");
                        } else {
                            println!("Incident {id} not found or already closed.");
                        }
                    }
                    None => {
                        let incidents = tokio::task::spawn_blocking(move || {
                            hermes_sqlite::list_incidents(&root, state.as_deref())
                        })
                        .await?
                        .map_err(anyhow::Error::from_boxed)
                        .context("list cron incidents")?;
                        if json {
                            let values = incidents
                                .iter()
                                .map(|incident| {
                                    serde_json::json!({
                                        "id": incident.id,
                                        "job_id": incident.job_id,
                                        "occurrence": incident.occurrence,
                                        "state": incident.state,
                                        "created_at": incident.created_at,
                                        "acked_at": incident.acked_at,
                                    })
                                })
                                .collect::<Vec<_>>();
                            println!("{}", serde_json::to_string_pretty(&values)?);
                        } else if incidents.is_empty() {
                            println!("No cron failure incidents recorded.");
                        } else {
                            for incident in incidents {
                                println!(
                                    "{}  {:<9}  job={}  occurrence={}",
                                    incident.id,
                                    incident.state,
                                    incident.job_id,
                                    incident.occurrence
                                );
                            }
                        }
                    }
                }
            }
            CronAction::Cancel { job, reason } => {
                let root = profiles.select(cli.profile.as_deref())?;
                let claims = SqliteCronClaims::open(root)
                    .await
                    .map_err(anyhow::Error::from_boxed)
                    .context("open profile cron claims")?;
                match claims
                    .cancel(&job, reason.as_deref())
                    .await
                    .map_err(anyhow::Error::from_boxed)
                    .context("release the cron claim")?
                {
                    Some(claim) => println!(
                        "Cancel requested for {} (occurrence {})",
                        claim.job_id, claim.occurrence
                    ),
                    None => println!("Nothing to cancel for {job}"),
                }
            }
            CronAction::Runs { job, limit } => {
                let root = profiles.select(cli.profile.as_deref())?;
                let records = tokio::task::spawn_blocking(move || {
                    hermes_sqlite::cron_run_history(&root, job.as_deref(), limit)
                })
                .await?
                .map_err(anyhow::Error::from_boxed)
                .context("read cron execution history")?;
                if records.is_empty() {
                    println!("No cron execution attempts recorded.");
                } else {
                    for record in records {
                        let claimed = record
                            .claimed_at
                            .and_then(|stamp| chrono::DateTime::from_timestamp(stamp, 0))
                            .map(|stamp| stamp.to_rfc3339())
                            .unwrap_or_else(|| "—".to_owned());
                        let reason = record
                            .reason
                            .as_deref()
                            .map(|reason| format!("  reason={reason}"))
                            .unwrap_or_default();
                        println!(
                            "{}  {:<9}  job={}  claimed_at={claimed}{reason}",
                            record.occurrence, record.status, record.job_id
                        );
                    }
                }
            }
            CronAction::CronStatus => {
                let root = profiles.select(cli.profile.as_deref())?;
                cron_status::status(&root)?;
            }
            CronAction::Doctor => {
                let root = profiles.select(cli.profile.as_deref())?;
                if cron_doctor::doctor(&root)? {
                    std::process::exit(1);
                }
            }
        },
        Action::Mcp { action } => match action {
            McpAction::Add {
                name,
                url,
                command,
                args,
                env,
                auth,
                token,
                connect_timeout,
            } => {
                let root = profiles.select(cli.profile.as_deref())?;
                mcp_cmd::add(
                    &root,
                    &name,
                    url.as_deref(),
                    command.as_deref(),
                    &args,
                    &env,
                    auth.as_deref(),
                    token.as_deref(),
                    connect_timeout,
                )?;
            }
            McpAction::Remove { name, yes } => {
                let root = profiles.select(cli.profile.as_deref())?;
                mcp_cmd::remove(&root, &name, yes)?;
            }
            McpAction::List { json } => {
                let root = profiles.select(cli.profile.as_deref())?;
                mcp_list::list(&root, json)?;
            }
        },
        Action::Skills { action } => match action {
            SkillsAction::List {
                source,
                enabled_only,
                json,
            } => {
                let root = profiles.select(cli.profile.as_deref())?;
                skills_list::list(&root, &source, enabled_only, json)?;
            }
            SkillsAction::OptOut { remove, yes } => {
                let root = profiles.select(cli.profile.as_deref())?;
                let _ = yes;
                skills_opt::opt_out(&root, remove)?;
            }
            SkillsAction::OptIn { sync } => {
                let root = profiles.select(cli.profile.as_deref())?;
                skills_opt::opt_in(&root, sync)?;
            }
            SkillsAction::Trust { path } => {
                let root = profiles.select(cli.profile.as_deref())?;
                skills_trust::trust(&root, path.as_deref())?;
            }
            SkillsAction::Untrust { path } => {
                let root = profiles.select(cli.profile.as_deref())?;
                skills_trust::untrust(&root, path.as_deref())?;
            }
            SkillsAction::Tap { action } => {
                let root = profiles.select(cli.profile.as_deref())?;
                match action {
                    SkillsTapAction::List => skills_tap::list(&root)?,
                    SkillsTapAction::Add { repo, path } => skills_tap::add(&root, &repo, &path)?,
                    SkillsTapAction::Remove { name } => skills_tap::remove(&root, &name)?,
                }
            }
            SkillsAction::Inspect { identifier, json } => {
                let root = profiles.select(cli.profile.as_deref())?;
                skills_list::inspect(&root, &identifier, json)?;
            }
        },
        Action::Plugins { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action {
                PluginsAction::List {
                    enabled,
                    user,
                    no_bundled,
                    plain,
                    json,
                } => plugins_cmd::list(&root, enabled, user || no_bundled, plain, json)?,
                PluginsAction::Show { name } => plugins_cmd::show(&root, &name)?,
                PluginsAction::Enable { name } => plugins_cmd::enable(&root, &name)?,
                PluginsAction::Disable { name } => plugins_cmd::disable(&root, &name)?,
                PluginsAction::Config { name } => plugins_cmd::config(&root, &name)?,
                PluginsAction::Capabilities { name } => {
                    plugins_cmd::capabilities(&root, name.as_deref())?
                }
                PluginsAction::AutoUpdate { state } => {
                    plugins_cmd::auto_update(&root, state.as_deref())?
                }
                PluginsAction::Remove { name } => plugins_cmd::remove(&root, &name)?,
                PluginsAction::Pack { action } => match action {
                    PackAction::Export { enabled_only, name } => {
                        plugins_cmd::pack_export(&root, enabled_only, &name)?
                    }
                    PackAction::Show { source } => plugins_cmd::pack_show(&source)?,
                },
                PluginsAction::Validate { path, json } => {
                    if !plugins_cmd::validate(&path, json)? {
                        std::process::exit(1);
                    }
                }
                PluginsAction::IdleTasks {
                    plugin,
                    pause,
                    resume,
                } => plugins_cmd::idle_tasks(
                    &root,
                    plugin.as_deref(),
                    pause.as_deref(),
                    resume.as_deref(),
                )?,
            }
        }
        Action::Clipboard { action } => match action {
            ClipboardAction::Image { out, json } => {
                let code = clipboard_cmd::image(&out, json)?;
                if code != 0 {
                    std::process::exit(code);
                }
            }
        },
        Action::Skin { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action {
                Some(SkinAction::Use { name }) => skin_cmd::use_skin(&root, &name)?,
                Some(SkinAction::Set { key, value, skin }) => {
                    let code = skin_cmd::set(&root, &key, &value, skin.as_deref())?;
                    if code != 0 {
                        std::process::exit(code);
                    }
                }
                Some(SkinAction::List) | None => skin_cmd::list(&root)?,
            }
        }
        Action::Migrate { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action {
                Some(MigrateAction::Xai { apply, no_backup }) => {
                    migrate_xai::run(&root, apply, no_backup)?
                }
                None => {
                    anyhow::bail!("agent import migration is not ported; use `hermes migrate xai`")
                }
            }
        }
        Action::Moa { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action {
                Some(MoaAction::Delete { name }) => moa_cmd::delete(&root, &name)?,
                Some(MoaAction::Configure { name }) => {
                    let _ = name;
                    println!("interactive MoA configure is not ported");
                    std::process::exit(1);
                }
                Some(MoaAction::List) | None => moa_cmd::list(&root)?,
            }
        }
        Action::Bundles { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action {
                Some(BundlesAction::Show { name }) => bundles_cmd::show(&root, &name)?,
                Some(BundlesAction::Create {
                    name,
                    skills,
                    description,
                    instruction,
                    force,
                }) => {
                    bundles_cmd::create(&root, &name, &skills, &description, &instruction, force)?
                }
                Some(BundlesAction::Delete { name }) => bundles_cmd::delete(&root, &name)?,
                Some(BundlesAction::Reload) => bundles_cmd::reload(&root)?,
                Some(BundlesAction::List) | None => bundles_cmd::list(&root)?,
            }
        }
        Action::Config { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            config_cmd::run(&root, action)?;
        }
        Action::Tools { summary, action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            tools_cmd::run(&root, action, summary)?;
        }
        Action::Checkpoints { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action.unwrap_or(CheckpointsAction::Status { limit: 20 }) {
                CheckpointsAction::Status { limit } => checkpoints_cmd::status(&root, limit)?,
                CheckpointsAction::Prune {
                    retention_days,
                    max_size_mb,
                    keep_orphans,
                    force,
                } => {
                    checkpoints_cmd::prune(&root, retention_days, max_size_mb, keep_orphans, force)?
                }
                CheckpointsAction::Clear { force } => checkpoints_cmd::clear(&root, force)?,
                CheckpointsAction::ClearLegacy { force } => {
                    checkpoints_cmd::clear_legacy(&root, force)?
                }
            }
        }
        Action::Backup {
            output,
            quick,
            label,
            keep,
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            if quick {
                backup_cmd::quick(&root, label.as_deref())?;
            } else {
                backup_cmd::full(&root, output, keep)?;
            }
        }
        Action::Debug { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action {
                DebugAction::Share {
                    lines,
                    local,
                    yes,
                    nous,
                    no_redact,
                } => {
                    let _ = (yes, nous);
                    if local {
                        debug_cmd::share_local(&root, lines, !no_redact)?;
                    } else {
                        debug_cmd::share_upload()?;
                    }
                }
                DebugAction::Delete { urls } => debug_cmd::delete(&urls)?,
            }
        }
        Action::Monitoring { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action {
                MonitoringAction::Status => monitoring_cmd::status(&root)?,
            }
        }
        Action::RefreshPrompts { session, json } => {
            let root = profiles.select(cli.profile.as_deref())?;
            if !refresh_prompts::run(&root, session, json).await? {
                std::process::exit(1);
            }
        }
        Action::PromptSize { platform, json } => {
            let root = profiles.select(cli.profile.as_deref())?;
            prompt_size::run(&root, &platform, json)?;
        }
        Action::Insights { days, source } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let report = tokio::task::spawn_blocking(move || {
                hermes_sqlite::insights_report(&root, days, source.as_deref())
            })
            .await?
            .map_err(anyhow::Error::from_boxed)
            .context("read session insights")?;
            println!("Hermes Insights (last {} days)\n", report.days);
            if report.sessions == 0 && report.messages == 0 && report.tokens == 0 {
                println!("No session data found for the last {} days.", report.days);
                return Ok(());
            }
            println!("Overview");
            println!("  Sessions:       {}", report.sessions);
            println!("  Messages:       {}", report.messages);
            println!("  Tokens:         {}", report.tokens);
            println!("  Estimated cost: {}", cost_label(report.cost));
            if report.included_cost_sessions > 0 {
                println!(
                    "  Included:       {} session(s) (subscription \u{2014} no provider invoice)",
                    report.included_cost_sessions
                );
            }
            if report.unknown_cost_sessions > 0 {
                println!(
                    "  Unknown cost:   {} session(s)",
                    report.unknown_cost_sessions
                );
            }
            if !report.models.is_empty() {
                println!();
                println!("Models");
                for model in &report.models {
                    println!(
                        "  {:<32} {:>6} calls  {:>10} tokens  {}",
                        model.model,
                        model.api_calls,
                        model.tokens,
                        cost_label(model.cost)
                    );
                }
            }
            if !report.platforms.is_empty() {
                println!();
                println!("Platforms");
                for (platform, count) in &report.platforms {
                    println!("  {platform:<16} {count} session(s)");
                }
            }
            if !report.activity.is_empty() {
                println!();
                println!("Activity");
                let peak = report
                    .activity
                    .iter()
                    .map(|(_, count)| *count)
                    .max()
                    .unwrap_or(1);
                for (day, count) in &report.activity {
                    let width = if *count == 0 {
                        0
                    } else {
                        ((*count as f64 / peak as f64) * 20.0).round().max(1.0) as usize
                    };
                    println!("  {day}  {}  {count} session(s)", "█".repeat(width));
                }
                let mut peak = report
                    .hours
                    .iter()
                    .filter(|(_, count)| *count > 0)
                    .collect::<Vec<_>>();
                peak.sort_by_key(|(hour, count)| (std::cmp::Reverse(*count), *hour));
                if !peak.is_empty() {
                    let labels = peak
                        .iter()
                        .take(5)
                        .map(|(hour, count)| format!("{} ({count})", hour12(*hour)))
                        .collect::<Vec<_>>()
                        .join(", ");
                    println!("  Peak hours: {labels}");
                }
                if report.weekdays.iter().any(|(_, count)| *count > 0) {
                    let days = report
                        .weekdays
                        .iter()
                        .filter(|(_, count)| *count > 0)
                        .map(|(day, count)| format!("{day} ({count})"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    println!("  Weekdays: {days}");
                }
                if report.active_days > 0 {
                    println!("  Active days: {}", report.active_days);
                }
                if report.max_streak > 1 {
                    println!("  Best streak: {} consecutive days", report.max_streak);
                }
            }
            if !report.tools.is_empty() {
                println!();
                println!("Tools");
                for (tool, count) in &report.tools {
                    println!("  {tool:<24} {count} call(s)");
                }
            }
            if !report.skills.is_empty() {
                println!();
                println!("Skills");
                for (skill, count) in &report.skills {
                    println!("  {skill:<24} {count} use(s)");
                }
            }
            if !report.top_sessions.is_empty() {
                println!();
                println!("Top sessions");
                for session in &report.top_sessions {
                    println!(
                        "  {:<34} {:>10} tokens  {}",
                        session.session_id,
                        session.tokens,
                        cost_label(session.cost)
                    );
                }
            }
        }
        Action::Model { refresh } => {
            let root = profiles.select(cli.profile.as_deref())?;
            model_cmd::run(&root, refresh)?;
        }
        Action::Usage {
            provider,
            json,
            local,
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            if local {
                let summary_root = root.clone();
                let summary = tokio::task::spawn_blocking(move || {
                    hermes_sqlite::usage_summary(&summary_root)
                })
                .await?
                .map_err(anyhow::Error::from_boxed)
                .context("read usage summary")?;
                usage_cmd::run_local(&root, &summary, json)?;
            } else {
                let code = usage_cmd::run_account(&root, provider.as_deref(), json).await?;
                if code != 0 {
                    std::process::exit(code);
                }
            }
        }
        Action::Hooks { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action.unwrap_or(HooksAction::List) {
                HooksAction::List => hooks_cmd::list(&root)?,
                HooksAction::Revoke { command } => hooks_cmd::revoke(&root, &command)?,
                HooksAction::Test {
                    event,
                    for_tool,
                    payload_file,
                } => {
                    hooks_cmd::test(&root, &event, for_tool.as_deref(), payload_file.as_deref())
                        .await?
                }
                HooksAction::Doctor => {
                    if !hooks_cmd::doctor(&root).await? {
                        std::process::exit(1);
                    }
                }
            }
        }
        Action::Login {
            provider,
            portal_url,
            inference_url,
            client_id,
            scope,
            no_browser,
            timeout,
            ca_bundle,
            insecure,
        } => {
            let _ = (
                provider,
                portal_url,
                inference_url,
                client_id,
                scope,
                no_browser,
                timeout,
                ca_bundle,
                insecure,
            );
            println!(
                "The 'hermes login' command has been removed.\nUse 'hermes auth' to manage credentials,\n'hermes model' to select a provider, or 'hermes setup' for full setup."
            );
        }
        Action::Logout { provider } => {
            let root = profiles.select(cli.profile.as_deref())?;
            let provider = match provider {
                Some(provider) => provider,
                None => {
                    let store = std::fs::read_to_string(root.join("auth.json"))
                        .ok()
                        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
                    let active = store
                        .as_ref()
                        .and_then(|store| store.get("active_provider"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .filter(|provider| !provider.is_empty())
                        .map(str::to_owned)
                        .or_else(|| {
                            let source = crate::profiles::read_config(&root).ok()?;
                            let config = hermes_config::document::parse_document(&source).ok()?;
                            hermes_config::document::get_path(&config, "model.provider")
                                .ok()
                                .flatten()
                                .and_then(serde_json::Value::as_str)
                                .map(str::trim)
                                .filter(|provider| !provider.is_empty())
                                .map(str::to_owned)
                        });
                    match active {
                        Some(provider) => provider,
                        None => {
                            println!("No provider is currently logged in.");
                            return Ok(());
                        }
                    }
                }
            };
            match auth_cmd::logout(&root, &provider) {
                Ok(()) => {}
                Err(error) if error.to_string().contains("no stored credentials") => {
                    println!("No auth state found for {provider}.");
                }
                Err(error) => return Err(error),
            }
        }
        Action::Auth { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action {
                AuthAction::Add {
                    provider,
                    auth_type,
                    label,
                    priority,
                    api_key,
                } => auth_cmd::add(
                    &root,
                    &provider,
                    auth_type.as_deref(),
                    label.as_deref(),
                    priority,
                    api_key.as_deref(),
                )?,
                AuthAction::List { provider } => auth_cmd::list(&root, provider.as_deref())?,
                AuthAction::Status { provider } => auth_cmd::status(&root, &provider)?,
                AuthAction::Remove { provider, target } => {
                    auth_cmd::remove(&root, &provider, &target)?
                }
                AuthAction::Refresh { provider, target } => {
                    auth_cmd::refresh(&root, &provider, target.as_deref())?
                }
                AuthAction::Disconnect { provider } => {
                    anyhow::bail!(
                        "provider '{provider}' does not support remote account disconnection; use `hermes auth logout {provider}`"
                    )
                }
                AuthAction::Upgrade => {
                    anyhow::bail!("free-tier Nous upgrade is not ported yet")
                }
                AuthAction::Reset { provider, target } => {
                    auth_cmd::reset(&root, &provider, target.as_deref())?
                }
                AuthAction::Priority {
                    provider,
                    target,
                    priority,
                } => auth_cmd::priority(&root, &provider, &target, priority)?,
                AuthAction::Logout { provider } => auth_cmd::logout(&root, &provider)?,
            }
        }
        Action::Fallback { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action {
                Some(FallbackAction::Remove) => fallback_cmd::remove(&root)?,
                Some(FallbackAction::Clear { yes }) => fallback_cmd::clear(&root, yes)?,
                Some(FallbackAction::Check { live, json }) => {
                    if live {
                        anyhow::bail!("fallback live inference probes are not ported yet");
                    }
                    if !fallback_cmd::run(&root, true, json)? {
                        std::process::exit(1);
                    }
                }
                _ => {
                    fallback_cmd::run(&root, false, false)?;
                }
            }
        }
        Action::Doctor { fix, ack } => {
            let root = profiles.select(cli.profile.as_deref())?;
            if !doctor_cmd::run(&root, fix, ack.as_deref())? {
                std::process::exit(1);
            }
        }
        Action::Status { full, deep } => {
            let root = profiles.select(cli.profile.as_deref())?;
            status_cmd::run(&root, full, deep).await?;
        }
        Action::Logs {
            log_name,
            lines,
            follow,
            level,
            session,
            since,
            component,
        } => {
            let root = profiles.select(cli.profile.as_deref())?;
            logs_cmd::run(
                &root,
                &logs_cmd::Options {
                    log_name: &log_name,
                    lines,
                    follow,
                    level: level.as_deref(),
                    session: session.as_deref(),
                    since: since.as_deref(),
                    component: component.as_deref(),
                },
            )?;
        }
        Action::Memory { action } => {
            let root = profiles.select(cli.profile.as_deref())?;
            match action {
                MemoryAction::Status => memory_cmd::status(&root)?,
                MemoryAction::Off => memory_cmd::off(&root)?,
                MemoryAction::Reset { yes, target } => memory_cmd::reset(&root, yes, &target)?,
            }
        }
        Action::Dump { show_keys } => {
            let root = profiles.select(cli.profile.as_deref())?;
            dump_cmd::run(&root, show_keys)?;
        }
        Action::Completion { shell } => {
            println!("{}", completion::script(shell, &profiles_dir));
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_one_turn(
    root: &std::path::Path,
    session: &mut SqliteSession,
    model: &mut ChatModel,
    tools: &impl hermes_runtime::ToolDispatcher,
    input: TurnInput,
    max_model_calls: usize,
    timeout: Duration,
    compaction: Option<hermes_runtime::compaction::CompactionPolicy>,
    json: bool,
) -> Result<()> {
    let session_label = session.id().as_str().to_owned();
    let _ = logs_cmd::append(root, "INFO", "agent", &session_label, "turn started");
    let cancel = CancellationToken::new();
    let interrupt = cancel.clone();
    let signal = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            interrupt.cancel();
        }
    });
    let (sender, receiver) = mpsc::channel(32);
    let run = run_turn(
        session,
        model,
        tools,
        input,
        sender,
        cancel,
        TurnLimits {
            max_model_calls,
            timeout,
            compaction,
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
            let _ = logs_cmd::append(
                root,
                "INFO",
                "agent",
                committed.session_id.as_str(),
                &format!(
                    "turn committed ({} chars)",
                    committed.response.chars().count()
                ),
            );
            write_event(
                TurnEvent::Committed {
                    session_id: committed.session_id,
                    response: committed.response,
                },
                json,
            )
            .with_context(output_error)?;
            Ok(())
        }
        Err(error) => {
            output??;
            let id = session.id().as_str().escape_debug();
            let _ = logs_cmd::append(root, "ERROR", "agent", session.id().as_str(), "turn failed");
            Err(anyhow::Error::from(error)).with_context(|| format!("session {id}"))
        }
    }
}

fn show_profile(profiles: &Profiles, name: &str) -> Result<()> {
    let details = profiles.show_details(name)?;
    let source = profiles::read_config(&details.path)?;
    let config = ModelConfig::parse(&source)?;
    let raw = hermes_config::document::parse_document(&source).unwrap_or_default();

    println!("\nProfile: {}", details.name);
    println!("Path:    {}", details.path.display());
    if let Some(display) = profiles.read_display_name(name)? {
        println!("Display name: {display}");
    }
    if let Some(model) = config.model {
        let provider = hermes_config::document::get_path(&raw, "model.provider")
            .ok()
            .flatten()
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|provider| !provider.is_empty());
        match provider {
            Some(provider) => println!("Model:   {model} ({provider})"),
            None => println!("Model:   {model}"),
        }
    }
    let gateway_running = hermes_config::gateway_pid::read(&details.path)
        .is_some_and(|pid| hermes_config::gateway_pid::alive(&pid));
    println!(
        "Gateway: {}",
        if gateway_running {
            "running"
        } else {
            "stopped"
        }
    );
    println!("Skills:  {}", crate::dump_cmd::skill_count(&details.path));
    if let Some(description) = profiles.read_description(name)? {
        println!("Description: {description}");
    }
    let distribution = details.path.join("distribution.yaml");
    if distribution.is_file() {
        let text = std::fs::read_to_string(&distribution)?;
        if let Ok(manifest) = hermes_config::document::parse_document(&text) {
            let field = |key: &str| {
                hermes_config::document::get_path(&manifest, key)
                    .ok()
                    .flatten()
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
            };
            if let Some(name) = field("name") {
                println!("Distribution: {}@{}", name, field("version").unwrap_or("?"));
                if let Some(source) = field("source") {
                    println!("Installed from: {source}");
                }
                println!("  (run `hermes profile info {name}` for full manifest)");
            }
        }
    }
    if let Some(alias) = crate::profile_alias::alias_for_profile(&details.name) {
        println!("Alias:   {alias}");
    }
    println!(
        ".env:    {}",
        if details.has_env {
            "exists"
        } else {
            "not configured"
        }
    );
    println!(
        "SOUL.md: {}",
        if details.has_soul {
            "exists"
        } else {
            "not configured"
        }
    );
    println!();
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
            | TurnEvent::ToolBlocked { .. }
            | TurnEvent::Usage { .. } => {}
        }
    }
    stdout.flush()?;
    Ok(())
}

/// `--toolset` accepts exactly the toolsets the tool registry defines.
fn toolset_parser() -> impl clap::builder::TypedValueParser<Value = Toolset> {
    use clap::builder::TypedValueParser as _;
    clap::builder::PossibleValuesParser::new(hermes_tools::registry::toolset_names())
        .map(|name| Toolset::from_name(&name).expect("possible values are registry toolsets"))
}
/// A session id becomes a default export file stem; refuse separators and parent hops so a
/// hand-written id cannot write outside `sessions/exports/`.
fn export_file_stem(id: &str) -> String {
    let stem: String = id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let stem = stem.trim_matches('.').to_owned();
    if stem.is_empty() {
        "session".to_owned()
    } else {
        stem
    }
}

/// Parse a prune age: bare number of days, or a duration like `5h`, `2d`, `1w`.
fn parse_age_seconds(value: &str) -> Result<f64> {
    let lowered = value.trim().to_lowercase();
    let (digits, unit) = match lowered.chars().last() {
        Some(unit @ ('s' | 'm' | 'h' | 'd' | 'w')) => (&lowered[..lowered.len() - 1], Some(unit)),
        _ => (lowered.as_str(), None),
    };
    let amount: f64 = digits
        .trim()
        .parse()
        .with_context(|| format!("invalid --older-than value: '{value}'"))?;
    anyhow::ensure!(amount >= 0.0, "--older-than must be non-negative");
    let seconds = match unit {
        Some('s') => amount,
        Some('m') => amount * 60.0,
        Some('h') => amount * 3600.0,
        Some('w') => amount * 7.0 * 86400.0,
        _ => amount * 86400.0,
    };
    Ok(seconds)
}

/// Parse a filter point in time: a duration (that long ago) or an ISO date/timestamp.
fn parse_point_in_time(value: &str, flag: &str) -> Result<f64> {
    if let Ok(seconds) = parse_age_seconds(value) {
        return Ok(std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |elapsed| elapsed.as_secs_f64())
            - seconds);
    }
    let trimmed = value.trim();
    for format in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%d"] {
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(trimmed, format) {
            return Ok(naive.and_utc().timestamp() as f64);
        }
    }
    if let Ok(date) = chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        return Ok(date.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp() as f64);
    }
    if let Ok(timestamp) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Ok(timestamp.timestamp() as f64);
    }
    anyhow::bail!(
        "Invalid value for {flag}: '{value}'. Use a duration like '5h', '30m', '2d', '1w', a bare number of days, or an ISO timestamp like '2026-07-05' or '2026-07-05 14:30'."
    )
}

fn relative_time(timestamp: f64) -> String {
    if timestamp <= 0.0 {
        return "—".to_owned();
    }
    let delta = chrono::Utc::now().timestamp() as f64 - timestamp;
    if delta < 60.0 {
        "just now".to_owned()
    } else if delta < 3600.0 {
        format!("{}m ago", (delta / 60.0) as i64)
    } else if delta < 86_400.0 {
        format!("{}h ago", (delta / 3600.0) as i64)
    } else if delta < 172_800.0 {
        "yesterday".to_owned()
    } else if delta < 604_800.0 {
        format!("{}d ago", (delta / 86_400.0) as i64)
    } else {
        chrono::DateTime::from_timestamp(timestamp as i64, 0)
            .map(|value| value.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| "—".to_owned())
    }
}

fn hour12(hour: u32) -> String {
    let clock = if hour.is_multiple_of(12) {
        12
    } else {
        hour % 12
    };
    format!("{clock}{}", if hour < 12 { "AM" } else { "PM" })
}

fn cost_label(cost: f64) -> String {
    if cost > 0.0 && cost < 0.01 {
        format!("${cost:.4}")
    } else {
        format!("${cost:.2}")
    }
}
