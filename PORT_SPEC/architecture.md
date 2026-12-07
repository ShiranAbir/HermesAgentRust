# Rust port architecture

## Ownership and data flow

Use a Cargo workspace. Shared contract types sit below the runtime and adapters.
CLI, TUI, gateway, and desktop entry points compose concrete adapters at startup.
Agent behavior stays in the runtime. Clients consume typed events and submit
commands over the appropriate transport.

- A resolved profile supplies its storage, credential, policy, and workspace
  scope. Acquire one turn lease per session. A turn owns its current message
  batch, budget, cancellation token, and bounded event queue.
- The runtime prepares model requests and handles model events, ordered tool
  results, and finalization. Providers own wire conversion and error
  classification. The tool dispatcher validates schemas and checks authorization
  immediately before invoking effects.
- `hermes-providers` (`crates/providers`) owns the model provider layer and no
  CLI or terminal concerns: the chat-completions, Anthropic messages and
  Responses wire clients (`model/`, including thinking, streaming, truncation
  and repetition handling), `ApiMode` resolution, named custom providers
  (`custom`), `auxiliary.<task>` routing, and the fixture model. Provider
  selection goes through the registry (`registry`): a `ProviderProfile` per
  built-in direct provider (`profiles/`, one module each, listed in
  `profiles::ALL`) and a `Transport` per `ApiMode` (`transports/`, listed in
  `transports::ALL`). Adding a provider plugin means adding a module and a table
  entry. `hermes-config` owns profile credential lookup (`credentials`), profile
  selection (`profiles`), the profile config/SOUL file helpers
  (`profile_config`) and the typed config schema (`schema`: `Config`, generated
  `schema_sections`, defaults < config.yaml < `${VAR}` expansion from a caller
  supplied environment, unknown keys ignored). The per-feature parsers
  (`approval`, `memory`, `model`, `web`, `review`) keep their coercion rules and
  are cross-checked against the schema defaults in tests; `toolsets` is a view
  over `Config`. The
  `cli` crate only wires these into the gateway, cron and interactive paths.
- `hermes-gateway` (`crates/gateway`) owns the OpenAI-compatible API server (`api_server`,
  re-homed as the `api_server` platform), the `Platform` trait (normalized
  `MessageEvent`/`SessionSource`, send/edit/react/typing/media, capability flags,
  `split_message` chunking), the Markdown-aware delivery chunker (`chunking`, upstream
  `base_chunking.py`: fences, links, pipe tables and UTF-16 measurement), `PlatformRegistry`,
  and the delivery contract (`DeliveryTarget`, `DeliveryResult`, `DeliveryLedgerRecord`, a
  `DeliveryRouter` that refuses every target while outbound delivery is disabled). No network
  transport implements `Platform` yet. It also temporarily hosts agent-side helpers shared with
  the CLI (`background_review`, `session_prompt`, `compaction::policy`) that await an
  agent crate. `cli` only wires `hermes gateway` to `api_server::run`.
- `hermes-exec` (`crates/exec`) owns command execution, modelled on upstream
  `terminal_backends/`: the `ExecBackend` trait (run with timeout, background
  spawn, signal, stdin, cwd mapping, cleanup; env passthrough via
  `CommandSpec`), a `BackendRegistry`/`resolve` keyed by `terminal.backend`
  (default `local`; upstream-known but unported names fail with an explicit
  error, unknown names with upstream's `Unknown environment type`), the
  `LocalBackend` (process groups, cfg-gated for Windows), bounded output
  capture, and the background process registry behind `process_manage`. It has
  no policy: the tools crate supplies credential redaction and approvals.
  `hermes-tools` calls it; remote backends are added as new `ExecBackend`s.
- `hermes-tools` (`crates/tools`) owns the model-facing tools and no CLI
  rendering, argument parsing or gateway HTTP: `read_file`, `write_file`,
  `patch` (+V4A), `search_files`, `terminal`/`process` (policy, guard and result
  envelopes; execution lives in `hermes-exec`), `todo`, `memory_tool` and the memory
  review core, the skills tools and skill review core, `web` (backends, policy,
  cache, safety), plus `lint`, `threat_scan`, `redact`, `workspace`,
  `directory`, and the
  dispatcher (`dispatcher::Tools`). The tool registry (`registry`, modelled on
  upstream `tools/registry.py` + `toolsets.py`) holds one `ToolEntry` per tool in
  `registry::ALL` (request order): name, aliases, toolset, `EffectClass`
  (read-only / workspace-write / external), native-write-policy flag, an
  availability check and a constructor. Toolsets (`registry::TOOLSETS`) resolve
  against the registry, and `--toolset` values come from it. Adding a tool means
  adding a module and one table entry. The `cli` crate only calls the crate.
- Persistence is profile-scoped behind typed repository methods, with SQLite via
  the safe rusqlite interface. Separate blocking SQLite work from Tokio's async
  executor. Define the durable outcome and retry behavior for each effect before
  wiring it into turn or scheduled-job recovery.
- Use Axum at the HTTP boundary. Keep gateway ticketing, RPC request and event
  envelopes, stdio and WebSocket behavior, and raw PTY contracts compatible.
  Use Ratatui for the terminal client, Dioxus for shared Rust/Wasm views, and
  Tauri for the desktop host.
- Port bundled Python plugins to Rust. Expose published plugin capabilities
  through an explicitly enabled external Python worker. The worker receives
  scoped credentials and a bounded protocol and runs with OS isolation. Require
  capability checks in the host and terminate stalled workers.

## Compatibility, safety, and performance

Preserve observable CLI behavior, wire formats, config precedence, and existing
feature semantics where recorded in the parity ledger. Import a consistent
upstream profile snapshot into a separate store. Preserve supported IDs and
relationships, validate before promotion, and keep cron and outbound delivery
disabled until cutover. Reject incomplete or unsupported imports with actionable
errors. Keep credentials out of errors, traces, and fixtures.

Forbid unsafe code throughout first-party Rust, including tests and build scripts.
Use reviewed dependency APIs for SQLite, PTYs, and operating system integration.
The normal Rust runtime starts without Python. Python is needed for differential
tests and explicitly enabled compatibility features.

Track cold startup, first event with a scripted provider, large-session resume,
peak memory, and concurrent gateway throughput using comparable release builds.
Profile allocation and I/O before optimizing. Preserve event order, cancellation,
and durable state semantics when changing performance-sensitive paths.

## Landing order

1. Typed contracts, deterministic model/tool adapter, durable session, CLI turn.
2. State import, configuration, model providers, session lifecycle, context, and memory.
3. Toolsets and approvals, execution, MCP, scheduling, gateway, and plugin ecosystem.
4. TUI, dashboard, desktop, platform packaging, and release validation.

Start each feature from `dev/port` on `feature/<area>-<name>`. Compare against
the pinned upstream and record the evidence in the ledger. Run applicable checks before merging each feature PR into `dev/port`.
Follow [the port checklist](TODO.md) for the next task.
