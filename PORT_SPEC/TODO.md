# Hermes Rust port checklist

Track the port against Nous Research Hermes Agent at
`403e21026342e4fb5856fee10926213e10b9e678`. Keep the
[parity ledger](parity.md) as the record of behavioral evidence. The
[upstream inventory](inventory.md) (data in `inventory/*.tsv`) lists every
upstream tool, command, route and key with its port status.

## Workflow

- Start each feature branch from the latest `dev/port`. Implement the first
  unblocked task in dependency order. Split a task into smaller feature PRs
  when its contracts can be validated independently.
- On each PR, record the upstream source, exercised behavior, tests, and
  compatibility gaps. Run formatting, Clippy, workspace tests, targeted
  Python differential checks where applicable, and the platform CI matrix.
  Keep first-party Rust free of unsafe code.
- Merge each validated feature branch back into `dev/port`. Verify the merge,
  update the checklist and ledger, then start the next feature from the new
  `dev/port` tip. Routine PRs do not require a separate designer review.
- Record blockers alongside the affected item and continue independent work.
  Mark an item complete only after its tested scope has merged.

## Merged foundation

- [x] Scripted turn loop, SQLite session lease, transcript, and resume (#1).
- [x] Interactive session IDs with exact spelling preserved (#2).
- [x] Named profile selection and separate session storage (#3).
- [x] Buffered OpenAI-compatible text turns and resume (#4).
- [x] OpenAI-compatible streamed text (#5).
- [x] Buffered and streamed call and result replay with fixture echo (#6).

## Remaining work in dependency order

- [ ] **Turn durability and recovery.** Verify cancellation, restart, and
  retry without repeating external effects.
  - [x] Save user input before calling the model and retry unanswered input
    without appending it twice.
  - [x] Persist fixture tool intent and each result at the upstream boundaries.
  - [x] Retry interrupted fixture batches while retaining completed results.
  - [x] Recover interrupted external invocations with an unknown-effect result
    and continue the batch without replaying the started call.
  - [ ] Verify effect reconciliation for production tools that can inspect or
    deduplicate operations in their backends.
- [ ] **Production tool dispatch.** Port schemas, toolsets, capability checks,
  approval flows, and execution lifecycles. Validate denied actions, filesystem
  and profile scope, timeouts, and child cleanup.
  - [x] Drive provider tool definitions and dispatch from the selected toolsets.
  - [x] Port the native `todo_list` tool and restore its snapshot on resume.
  - [x] Port the native `clarify` tool: schema, 1–5 question validation, choice and
    multi-select limits, the `(Recommended)` label, redacted display copy, answered/skipped/
    unanswered result JSON, and a plain-REPL stdin prompt with numbered choices, an `Other`
    free-text path and cancel-on-EOF. Gateway/TUI transports remain open.
  - [x] Port `session_search` discovery and browse: case-insensitive scan over stored message
    payloads (selecting `messages.sequence` or `rowid` as the real schema provides), hidden-source
    exclusion, cron demotion, role filtering, newest/oldest ordering and marked snippets.
    Scroll/read/search-in-session shapes, FTS5 ranking, lineage projection and hydration bookends
    remain open.
  - [x] Gate external invocations on per-call approval and persist refusals
    without starting the tool.
  - [ ] Port approval prompts, policy configuration, and grants.
    - [x] Resolve bounded prompt outcomes and keep session grants in memory.
    - [x] Persist permanent grants per profile and expose listing and revocation.
    - [x] Load the core approval settings from the selected profile.
    - [x] Apply `HERMES_YOLO_MODE`, `approvals.mode: off`, and
      `approvals.single_query_mode` to workspace `write_file` and `patch`.
    - [ ] Wire CLI and gateway prompt transports.
      - [x] Add an interactive CLI prompt: `hermes chat` without `-q` runs a
        line-oriented session with the classic `once/session/always/deny`
        prompt, timeout, and persisted `always` grants.
      - [x] Port the classic-CLI slash commands the Rust port can back: `/help`,
        `/new` (`/reset`), `/clear`, `/history`, `/usage`, `/compress`
        (`/compact`), `/model` (show, `<name>`, `--provider` custom entries and the openrouter/anthropic built-ins with aliases, `--global` (rewrites stale base_url/api_mode), `model.persist_switch_by_default`, API-local switch note,, `--session`, `--once`, `reset`), `/approvals [mode]`
        (show and persist), `/status`, `/resume <exact-id>`, `/quit --delete`,
        plus the registry, prefix expansion and unknown-command hints.
      - [x] Port `/retry` and `/undo [N]` over a durable soft-delete session rewind
        (`SqliteSession::rewind_user_turns`; compaction-prefix turns are refused).
      - [ ] Port the remaining slash commands:
        `/model` `--reasoning`, `--refresh`, `--runtime`, built-in (non-custom) `--provider`
        names and the picker, `/status` egress line,
        expanded `/context all`, full `/save` metadata and force-mode redaction, picker/number resume selection, and
        `/compress here|focus|--preview`.
      - [x] Port `/yolo` (per-session approval bypass, locked by a profile `.env` or
        process `HERMES_YOLO_MODE`, cleared by `/new` and `/resume`) and `/memory`
        (`pending`, `approve`, `reject`, `approval <on|off>` over `memory.write_approval`
        and `<profile>/pending/memory`). Memory writes stage when `memory.write_approval` is on and replay on
        `/memory approve`. Open: persisting `/yolo` in session metadata, ANSI state colors.
      - [x] Report the native Rust package version and target with `/version` (`/v`).
      - [x] Resolve `/resume` targets by exact title or unique ID prefix.
      - [x] Port `/title`: show the active session ID and title, sanitize and
        queue titles before the first turn, save after its first message, and
        reject duplicate titles.
      - [x] Port `/new <title>` and `/reset <title>`: strip inline skip tokens,
        sanitize and queue valid titles for the new session, and start untitled
        with the upstream warning when a title is invalid or already used.
      - [x] Show a read-only estimated context breakdown in interactive chat.
      - [x] Export the current local transcript with `/save json|md|html` without overwriting files.
      - [ ] Port the TUI and multi-line input.
      - [x] Wire the gateway approval transport: streamed chat turns emit
        `approval.request` and take answers at `POST /v1/runs/{id}/approval`;
        buffered turns resolve from `approvals.unattended_mode`.
      - [x] Port `/v1/runs` create, status, events (SSE with replay) and stop,
        including `approval.responded`.
      - [x] Port the `/v1/runs` concurrency cap (`gateway.api_server.max_concurrent_runs`,
        429), `tool.completed` previews and error flags, prepare-versus-model
        error text, and `turn_exit_reason` / `runtime` fields.
      - [x] Port `/v1/runs/{id}/steer` (queued text delivered as a user message
        after the next tool batch, leftover text as `pending_steer` on the
        terminal event; also drained before each model call that follows a tool
        result, as upstream's pre-API-call drain) and the authority-less
        `clarify` and `resolve-unknown` refusals.
      - [x] Port the durable `/v1/runs` idempotency store: keys, fingerprints
        and run status persist in the profile's `sessions.sqlite3`
        (`hermes_sqlite::SqliteRunStore`, 24 hour retention of terminal rows),
        replay and status survive a restart, and a run whose gateway died
        reads `interrupted`. A hydrated run whose turn belongs to another
        process refuses `stop` with `run_not_active` and `steer` with
        `run_not_accepting_steer` instead of marking it stopping or queuing text.
      - [ ] Port the rest of `/v1/runs` (room-grant retention and
        `acknowledged_at`, durable events, session authority behind clarify and
        resolve-unknown, cap on chat and responses turns),
        `resolve_all`, and
        approvals on the Responses and session-chat surfaces.
    - [ ] Decide whether ordinary workspace writes should stay fail-closed.
      Upstream gates only `~/.ssh/config` and shell startup files, which Rust
      already hard-denies by path.
    - [x] Apply cron and unattended-platform modes and import upstream
      permanent allowlist entries. Explicit `cron run` resolves approvals from
      `approvals.cron_mode`; `approvals import-allowlist` imports
      `command_allowlist`.
    - [x] Consult imported grants at approval time: the `terminal` tool matches
      `command_allowlist` entries (exact text or glob, gated by the compound-command check) and grants by pattern key and legacy alias.
  - [x] Enforce selected toolset scope before approval and replay blocked
    calls as ordinary tool results.
  - [x] Port `hermes tools list|enable|disable --platform` and the bare/`--summary` report:
    registry-backed validation, the port's default CLI toolsets, comment-preserving
    `platform_toolsets.<platform>` writes, and per-platform summaries.
  - [ ] Port the interactive `hermes tools` configuration UI, provider post-setup hooks and
    upstream platform-scoped toolset restrictions.
  - [ ] Port path and backend execution scope and remaining toolsets.
    - [x] Extract command execution into `hermes-exec`: the `ExecBackend` contract (run with
      timeout, background spawn, signal, stdin, cwd mapping, cleanup), a backend registry keyed
      by `terminal.backend` (local implemented; upstream-known but unported names fail explicitly
      and unknown names use upstream's `Unknown environment type`), bounded output capture, and
      the background process registry moved out of `hermes-tools`. Docker, SSH, Modal, Daytona
      and Vercel Sandbox backends, requirement checks, PTYs, persistent shell snapshots and
      surfacing the unavailable reason remain open.
    - [x] Port the `web` toolset (`web_search`, `web_extract`) on upstream's default
      Firecrawl backend (`FIRECRAWL_API_KEY` / `FIRECRAWL_API_URL`): schemas, SSRF and
      secret-URL gates, char budget with head+tail truncation, base64 image placeholders,
      binary-page detection, redaction, `--toolset web` and gateway `platform_toolsets`.
      Also Tavily, Perplexity, Exa, Parallel, Keenable, SearXNG and Brave (free) with
      `web.backend` / `web.search_backend` / `web.extract_backend` selection and autodetect.
      Also the `web_search` memo (in-memory, single-flighted, limits bucketed to 10/20/50/100)
      and the `web_extract` disk cache under `cache/web` (`web.cache_enabled`,
      `web.cache_ttl_minutes`, `web.cache_exempt_hosts`; cached final URLs re-run the website
      blocklist and private-URL gates on every hit).
      DDGS, xAI, OpenAI-native, the Nous gateway, keyless tiers and `web.provider_tier` remain open.
    - [x] Port the `security.website_blocklist` policy for `web_extract` (config domains and
      shared files, `*.` globs, parent-domain match, fail-open on bad config, `blocked_by_policy`
      on refused entries and on blocklisted redirect targets). Open: the other URL-capable tools
      (vision, browser, skills hub).
    - [x] Port `security.allow_private_urls` (with legacy `browser.allow_private_urls`, env
      `HERMES_ALLOW_PRIVATE_URLS` incl. explicit-false precedence) and `security.fake_ip_ranges`
      (undeclarable-range validation) for the web SSRF gate; defaults stay restrictive and the
      metadata floor is never lifted. Open: managed-scope pin, netmask-style CIDR entries.
    - [x] Port the foreground `terminal` tool on the local backend: schema, workspace
      cwd scope, timeout with process-group kill, truncation and redaction, dangerous
      command detection (subset), approval flow, and unknown-effect recovery.
    - [x] Port terminal `background=true`, over-cap timeout promotion and the
      `process_manage` tool (list/poll/log/wait/kill, stdin errors) on the local backend
      with output caps, process-group kill on kill and on session end. Notifications,
      watch patterns, heartbeat, `persist_on_release`, handoff and restart
      persistence are recorded gaps.
    - [x] Gateway-lifetime background process registry shared across requests, ids
      scoped per session (foreign ids answer `not_found`), killed on SIGINT/SIGTERM
      shutdown. The `processes.json` restart-recovery checkpoint is a recorded gap.
    - [x] Port `hermes checkpoints [status|list|clear|clear-legacy]`: report the checkpoint base,
      store/legacy sizes, project count, per-project workdir/commits/last-touch/state and legacy
      archives, clear the base or legacy archives with `--force`, and prune orphan/stale projects
      (retention days, `--keep-orphans`, orphan preview + `--force`) plus old legacy archives.
      Store GC, the max-size cap, orphan confirmation binding and the interactive prompt remain
      open.
    - [ ] Terminal gaps: PTY and stdin for background processes, non-local
      backends, persistent shell state, the full detection tables, spill files, and
      default `hermes-api-server` exposure (see the parity ledger).
    - [x] Add workspace-scoped `read_file` for UTF-8 text pagination.
    - [x] List workspace directories through `read_file`.
    - [x] Find workspace names by glob through `search_files`.
    - [x] Find files with matching lines and count matches through regex search.
    - [x] Mask credentials on raw HTTP header lines returned by `read_file`.
    - [x] Mask common contiguous provider keys in `read_file` output.
    - [x] Return redacted matching lines from single-line regex searches.
    - [x] Protect PEM and PGP private-key blocks across reads and searches.
    - [x] Return surrounding lines for workspace regex matches.
    - [x] Create new workspace text files through the approval and effect checkpoint.
    - [x] Create missing workspace parent directories after approval.
    - [x] Reject invalid JSON, YAML, and TOML before workspace writes.
    - [x] Refuse workspace writes containing read-file display text.
    - [x] Permit an approved overwrite after a complete fresh read or own write.
    - [x] Block overwrites after partial or redacted reads or an external edit.
    - [x] Preserve an existing UTF-8 BOM and CRLF line endings on overwrite.
    - [x] Deduplicate identical workspace read pages and stop unchanged-read loops.
    - [x] Report merge conflicts and large-file guidance on workspace reads.
    - [x] Apply approved literal targeted patches with snapshot checks and a diff.
    - [x] Add the pinned `line_trimmed` fallback for workspace patches.
    - [x] Match horizontal whitespace runs and retain replacement indentation.
    - [x] Match escaped control characters and refuse ambiguous line-break replacements.
    - [x] Report a verified already-applied patch without writing.
    - [x] Match hard-wrapped anchors in the supported ASCII-whitespace subset.
    - [x] Match Unicode-normalized anchors (`unicode_normalized`) while preserving file typography.
    - [x] Port V4A multi-file patches (`patch` argument): Add, Update, Delete, and Move,
      validated in full before any write.
    - [x] Port the similarity fuzzy patch strategies (`block_anchor`, `context_aware`;
      `indentation_flexible` and `trimmed_boundary` are subsumed by `line_trimmed`).
    - [x] Port the Unicode-whitespace hard-wrap subset of `whitespace_collapsed`.
    - [x] Port read_file `N|` gutter recovery for targeted and V4A patches (strip, whole-line rule
      for a single numbered line, `new_string` gutter refusal, stripped note, miss suffix).
    - [x] Port patch match diagnostics: `Did you mean` hints on no-match, the `Found N matches`
      listing of matching lines in ambiguity errors, and the similarity-strategy boundary
      `note`, for both the targeted patch and V4A.
    - [x] Port the stale-edit `_warning` for targeted and V4A `patch` (mtime drift since
      the last read or write, partial-read notice; never-read files stay silent).
    - [x] Port V4A deleting files above the read limit (no content needed, `# Deleted:` diff)
      and the per-file `lint` result field for added and updated files.
    - [x] Run the real linters (`node`, `npx tsc`, `go vet`, `rustfmt`, Python parse) when
      present, with the lint-delta text, and add `lint` to `write_file` and single-file `patch`.
    - [ ] `lsp_diagnostics` and the LSP-dependent lint tiers (LSP skip, trusted-workspace
      skip, managed Node).
    - [ ] Port document reads, redaction and read tracking, writes,
      search, and backend-specific file behavior.
- [ ] **Profiles, configuration, and migration.** Port config precedence,
  credential resolution, profile lifecycle, and snapshot import into a separate
  Rust store. Verify preserved IDs and relationships, rollback, stale state,
  and cutover with cron and outbound delivery initially inactive.
  - [x] Resolve the CLI model and endpoint from selected-profile settings and explicit flags.
  - [x] Import one text-only Python SQLite session into the selected Rust profile, preserving its exact ID and message order/content atomically.
  - [x] Import completed Python tool-call batches and resume without replay.
  - [x] Require a standalone snapshot, read it through an immutable SQLite URI, and verify source directory entries and bytes stay unchanged.
  - [x] Import multiple selected Python sessions in one destination transaction.
  - [x] Show profile path, configured model, and file presence without exposing credentials.
  - [x] Port `hermes config path`, `env-path`, `get`, `set`, `unset`, `show`, `edit` and `check`
    over the selected profile: the bundled upstream `DEFAULT_CONFIG` merge, escaped-dot and
    greedy literal key navigation, comment-preserving nested block edits, scalar and
    structured-literal coercion, list/mapping shape guards, credential masking (`--raw` opt-out),
    credential-shaped `.env` routing, bare `model` redirection and `--force` section replacement.
    `config show` prints API-key presence (masked), model/display/terminal/timezone/compression/
    paths sections, personality, user-preview line counts, backend-specific docker/modal/daytona/
    vercel/ssh details, compression token caps and target ratios, auxiliary vision overrides,
    messaging-platform state, skill-declared config settings, a stale `HERMES_MAX_ITERATIONS`
    warning and the edit/set/setup footer; `config check` prints the
    config version (up-to-date/update available), flags unknown `platform_toolsets`/`toolsets`
    names and reports stale root-level provider/base_url keys and a `HERMES_MAX_ITERATIONS` env
    ghost. `config edit` seeds a missing config.yaml with the bundled defaults before opening the
    editor.
  - [x] Port `hermes config migrate` schema filling: add missing `DEFAULT_CONFIG` keys with their
    defaults, preserve comments, stamp `_config_version` only through the last successful step
    (a failed step leaves the prior version and later steps wait), report missing optional
    environment variables, and refuse a file written by a newer build.
  - [x] Port the 20 → 21 config migration: when `plugins.enabled` is absent, grandfather
    installed `plugins/*/plugin.yaml` manifests (minus `plugins.disabled`) into the opt-in
    allow-list.
  - [x] Port the 22 → 23 config migration: create `logs/curator/` for curator runs; the curator
    default keys are already supplied by schema filling.
  - [x] Enforce the config-migration support floor and unversioned gating: explicit versions
    below 12 are refused without a write, and a config without `_config_version` runs only the
    legacy-key steps before being stamped. Step 54 → 55 records core-era DingTalk/WeCom use in
    `_left_core_used` for the later Labs plugin install.
  - [x] Port the 11 → 12 config migration: convert the legacy `custom_providers` list into
    normalized `providers:` entries (kebab/hostname keys with collision suffixes, camelCase
    aliases, canonical transports, models/headers/SSL fields), then remove the legacy list.
  - [x] Port the 51 → 52 browser migration: drop `browser.backend`/`extension_control`, move
    `AGENT_BROWSER_*` settings from `.env` into `browser.*` without overriding values that already
    won, and pin a relative profile directory.
  - [x] Port the post-migration suspicious-MCP pass: mark exfiltration-shaped `mcp_servers`
    entries `enabled: false` with per-issue warnings while keeping the stanza for auditability,
    sharing the doctor heuristics.
  - [x] Enforce the config migration floor and unversioned gating: configs with an explicit
    version below 12 are refused without writing, unversioned configs run only the legacy-key
    steps, and step 54 → 55 records core-era DingTalk/WeCom platform use in `_left_core_used`.
    Missing defaults are reported rather than materialised.
  - [x] Port the stale-default rewrite ladder: 24 → 25 (`model_catalog.ttl_hours` 24 → 1),
    30 → 31 (`agent.verify_on_stop` missing/`auto` → false), 31 → 32 (literal true → false),
    34 → 35 (`display.background_process_notifications` `all` → `concise`), 35 → 36
    (`delegation.max_iterations` 50 → 250), 36 → 37 (`delegation.max_concurrent_children` 3 → 10),
    39 → 40 (drop the seeded `ttl_hours: 1`), 41 → 42 (drop `cron.model_drift_guard`), 42 → 43
    (drop `gateway.multiplex_profile_allowlist`), 46 → 47 (drop `compression.threshold_tokens:
    256000`), 50 → 51 (drop `cron.bot_chat_delivery_timeout_seconds`) and 52 → 53
    (`agent.clarify_timeout` 3600 → 90), preserving explicit user values.
  - [x] Port the 13 → 14 config migration: move a legacy flat `stt.model` into the provider
    section (`stt.local` for local whisper model names, otherwise `stt.<provider>`), keeping an
    explicit nested model and dropping OpenAI names for local whisper.
  - [x] Port the 40 → 41 config migration: strip the plugin-era "## Messaging other agents"
    section from every roster `SOUL.md` (default plus live named profiles), leaving other
    headings intact.
  - [x] Port the 33 → 34 config migration: reset a saved `display.personality` name to none
    with the upstream notice; the rendered `agent.system_prompt` scrub needs the personality
    catalog and remains open.
  - [x] Port the 28 → 29 config migration: rename `memory.write_mode`/`skills.write_mode`
    (`approve` → true, anything else → false) to `write_approval` and remove the old key.
  - [x] Port the 16 → 17 config migration: move non-empty `compression.summary_model`/
    `summary_provider`/`summary_base_url` into `auxiliary.compression` unless that slot already has
    an explicit value, then remove the legacy keys.
  - [x] Port the 15 → 16 config migration: move `display.tool_progress_overrides` entries into
    `display.platforms.<platform>.tool_progress`, preserving an existing per-platform value.
  - [x] Port the 12 → 13 config migration: clear dead `LLM_MODEL`/`OPENAI_MODEL` keys from
    `.env`, leaving other env keys untouched.
  - [x] Port the 53 → 54 config migration: drop `prompt_caching.cache_ttl: "5m"` only when it
    still carries the installer template's comment, keeping a bare user pin with an informational
    notice.
  - [x] Port the 47 → 48 config migration: drop `terminal.docker_image`/`modal_image`/
    `daytona_image`/`singularity_image` values still holding the old plain sandbox defaults so
    the file follows the desktop-stack default.
  - [x] Port the 44 → 45 config migration: append the Connections toolset to saved explicit
    `platform_toolsets` lists unless declined in `known_builtin_toolsets` or disabled globally,
    and rewrite the old curator stale/archive defaults (30/90 → 14/30).
  - [x] Port the 48 → 49 config migration: drop a saved `terminal.vercel_runtime: node24` plus its
    `.env` mirror so the managed image default applies.
  - [x] Port the 55 → 56 config migration: move a MoA reference slot on
    `openai-codex/gpt-5.5` to `gpt-6.1-sol` in named presets and the legacy flat mapping.
  - [x] Port the 45 → 46 and 49 → 50 config migrations: carry an MCP server's editor
    `disabled: true` onto `enabled: false` (dropping the inert key), and remove the retired
    `security.tirith_*` scanner keys.
  - [x] Port the 37 → 38 config migration: drop `nemo_relay` and
    `observability/nemo_relay` from `plugins.enabled` with the upstream warning, for configs below
    version 38.
  - [x] Port the 38 → 39 config migration: strip the retired `bfl` toolset from
    `platform_toolsets` and `known_builtin_toolsets` for configs below version 39, with the
    upstream removal notice; a config already at a newer version keeps its saved lists.
  - [x] Port the 32 → 33 config migration: fold a raised deprecated
    `delegation.max_async_children` into `delegation.max_concurrent_children`, then remove the
    deprecated key, for configs below version 33.
  - [x] Fix `config show`/`check`/`set` CR gaps: a bare scalar `model:` is shown, plugin
    toolsets (`mcp-*`, `no_mcp`, `hermes-<platform>`) are accepted, root `provider`/`base_url`
    and `api_base` redirect into the model section, container-type guards stay in place, the
    missing-option count skips bookkeeping keys and does not descend into `moa.presets`, and an
    empty flow root `{}` is replaced with a block root so a fresh profile can be edited.
  - [ ] Port the remaining config gaps: managed-scope pins, external secret sources beyond
    `${env:VAR}`, check diagnostics, the live-gateway notification, terminal env bridges, and the
    remaining `config show` details (managed-scope banner, install path, bundled-skill config
    discovery and stale-env warnings).
  - [x] Read the `terminal` section's timeout, cwd, home_mode, lifetime_seconds,
    process_wait_auto_notify, client_env_passthrough and docker_mount_cwd_to_workspace;
    `terminal.timeout` drives the default command timeout, while the backend-dependent values
    await Docker/SSH/Modal and the wait-notification behavior.
  - [x] Port `hermes dump` setup summaries: version/OS/profile/home (the version line carries the
    build's git commit and commit date), model and provider, effective terminal backend, API-key
    presence with optional redacted prefixes (including keys held only in the `auth.json`
    credential pool), toolsets, MCP servers, memory provider, platforms, cron and skill counts,
    and user config overrides.
  - [x] Warn in `hermes dump` when a key is set only in the shell/process environment and not
    in the profile `.env` file (`managed/desktop backend may not see it`), while `.env` keys
    stay plain `set`.
  - [x] Report gateway port state in `hermes dump` by probing `API_SERVER_HOST:PORT` (blocking
    connect), platforms enabled in `platforms.<name>.enabled`, plugin names enabled in
    `plugins.enabled`, and installed `plugins/*/plugin.yaml|yml` manifests. Plugin versions/source
    annotations remain open.
  - [x] Port `hermes completion bash|zsh|fish`: walk the live clap parser and print the
    upstream-style script, including top-level commands, subcommands and flags, and
    profile-name completion after `-p`/`--profile` and for profile actions that take a name.
    The profile directory follows the command's `--state-dir` (falling back to `~/.hermes`)
    and is shell-quoted in the generated script.
  - [x] Port `hermes doctor` diagnostics for config/.env parse and presence, the terminal
    backend, session-store readability, cron-store parse, skills, profiles and API-key presence
    (including credential-pool keys) and stored auth providers, with a findings summary and exit
    code; `--fix` migrates stale root-level provider/base_url keys into `model:`, removes a stale
    `HERMES_MAX_ITERATIONS` `.env` ghost and runs the config-version migration. `--ack <id>`
    persists a known advisory acknowledgement into `security.acked_advisories` (unknown IDs exit
    2). A missing config.yaml is reported, and `--fix` seeds it from the bundled defaults. External
    git/rg/node versions, retired Codex models, retired xAI model references and retired
    idle/daily `session_reset` policies are reported; the directory structure (cron/sessions/
    logs/skills/memories) and SOUL.md are checked, with `--fix` creating missing dirs and a SOUL
    template; gateway pid liveness and the ESTOP pause are reported, and MCP server entries are
    checked for shell inline scripts, egress tools, persistence paths and known compromise
    indicators, and configured toolsets are checked against the native registry. Model and
    auxiliary provider credentials are validated, and `--fix` coerces a scalar `model:` into a
    model section while migrating stale root keys. Advisory detection/banners, OAuth provider
    status, service supervision and package/network probes remain open.
  - [x] Port `hermes backup --quick`: timestamped state snapshots under `state-snapshots/`
    with config.yaml, .env, auth.json, sessions.sqlite3 and cron/jobs.json, a size manifest,
    atomic staging, label collisions, pruning beyond the quick retention limit and a
    `VACUUM INTO` snapshot when the SQLite store has active sidecars; a snapshot is built beside
    its destination and only replaces an existing file after success, and the source is never
    its own destination. The full zip backup and snapshot restore remain open.
  - [x] Port `hermes status`: the one-screen summary (model, provider, authenticated providers
    including `auth.json` credential-pool keys, gateway, platforms, jobs) and the environment,
    terminal, API-key, auth-provider, platform, cron and session sections; `--full`/`--deep`
    print every ported section. The gateway row probes `API_SERVER_HOST:PORT/health`;
    `--deep` checks the session store's clean-open health, cron-store parsing, OpenRouter
    reachability when a key is configured, and whether port 18789 is in use. The summary shows the
    ESTOP banner and honors `TERMINAL_ENV` for the terminal backend. PID/lock liveness and OAuth
    provider rows remain open.
  - [x] Port `hermes clipboard image --out PATH [--json]`: read this machine's clipboard image
    through Wayland `wl-paste` then X11 `xclip`, write it atomically to `--out`, report the path,
    magic-byte MIME type and byte count, and use upstream's exit codes (0 written, 1 no image,
    3 no tool, 4 write failed). macOS, Windows/WSL PowerShell extraction, text writes and
    non-PNG normalization remain open.
  - [x] Port `hermes logs`: list profile log files with sizes and ages; tail the last N lines
    (chunked reads for files over 1 MiB) with level, session, `--since` and component filters,
    carrying the verdict of unstamped continuation lines; live `--follow`. Update and handoff
    logs are read from the Hermes home rather than a named profile, and `logs list` adds a home
    section for named profiles. CLI chat, explicit cron runs and scheduler ticks append structured
    `agent.log` lines, and gateway chat/run requests append `gateway.log` lines. Appends rotate
    at `logging.max_size_mb` with `logging.backup_count` generations (`0` truncates); age-based
    retention and concurrent-writer rotation remain open.
  - [x] Resolve credentials and env through the selected profile `.env` (python-dotenv syntax, `.env` beats process env, launch-only keys, profile isolation, no process-env mutation) for all three provider adapters, Firecrawl, the gateway API settings and yolo mode.
  - [x] Expand `${VAR}`, `${VAR:-default}`, `${VAR-default}` and `$VAR` in profile `.env` values in
    file order (earlier lines win over the process environment, `\$` escapes a dollar sign, an
    unresolved reference is empty) as python-dotenv does.
  - [x] Expand `${VAR}` / `${env:VAR}` references in `config.yaml` string values when the merged
    config is read; unresolved and non-env secret sources stay verbatim and edits keep the raw
    template.
  - [ ] Credential gaps: project `.env`, `.op.env`/external secret sources, managed `.env`,
    credentials in `config.yaml`, and remaining raw env reads (terminal timeout, proxies, skills
    platform).
  - [x] Preserve session parent IDs and timestamps in atomic imports.
  - [x] Preserve Python session source labels during atomic imports.
  - [x] Preserve Python session title, model, end reason, and token counters during atomic imports.
  - [x] Preserve Python message timestamps, token counts, finish reasons, and reasoning fields during atomic imports.
  - [x] Preserve Python session cost, billing, cwd/git, origin/chat identifier columns and derived message/tool-call counts during atomic imports.
  - [x] Maintain `message_count`/`tool_call_count` atomically on every appended message (new and imported sessions), as upstream `_bump_session_counters` does.
  - [x] List bounded Rust profile sessions read-only, ordered by last activity, with default
    automated/empty filtering, `--all` / `--source` overrides, `--title` substring filtering,
    `--workspace` filtering (git repo root or cwd path/basename), a workspace column when any
    session carries one, relative last-active formatting and `--limit 0` (no rows). A missing
    title falls back to the first user-message preview, and `--min-messages`/`--max-messages`,
    `--min-tokens`/`--max-tokens`, `--min-cost`/`--max-cost` and
    `--min-tool-calls`/`--max-tool-calls` filter on stored counters. `--newer-than`/`--before`/
    `--after` accept durations or ISO timestamps, and `--end-reason`, `--cwd`, `--model`,
    `--provider`, `--user`, `--chat-id`, `--chat-type` and `--branch` filter metadata. Archived
    rows are hidden unless pinned, NULL sources count as `cli` for source filters/stats, and
    metadata-only sessions resolve and delete. Lineage projection and pagination remain open.
  - [x] Port `hermes sessions archive --older-than <age> [--source] [--title] [--dry-run]
    [--yes]`: parse bare days or h/d/w durations, apply source/title filters, list candidates,
    spare pinned sessions, confirm, and set the archived flag through each session lease.
    Remaining filters, lineage pins and routing/media cleanup stay open.
  - [x] Port `hermes sessions prune --older-than <age> [--source] [--title] [--dry-run]
    [--yes] [--include-pinned] [--include-archived] [--never-active]`: parse bare days or
    h/d/w durations, apply source/title filters, list candidates, spare pinned and archived
    sessions by default, restrict to never-used sessions with `--never-active`, scan beyond the
    old 200-row cap, default to 90 days when `--older-than` is omitted, confirm, and delete each
    candidate through its session lease (empty sessions by row deletion). Remaining filters,
    lineage pins and routing/media cleanup remain open.
  - [x] Port `hermes sessions set-journal-mode <delete|wal> [--db PATH] [--force]`: verify the
    SQLite header, refuse a store with non-empty `-wal`/`-shm`/`-journal` sidecars unless
    `--force`, switch an existing store's journal mode offline and verify SQLite's reported
    mode; a missing store is refused and never created. The full holder scan remains open.
  - [x] Port `hermes sessions clean-markers [--dry-run] [--no-backup]`: clear bare `[marker]`
    content from assistant tool-call rows, reporting ids and taking a `VACUUM INTO` backup before
    the write. Only the payload's `content` field changes.
  - [x] Port `hermes sessions repair [--check-only] [--no-backup]`: report whether the store
    opens cleanly (SQLite integrity check plus required tables), take a timestamped raw backup,
    initialize missing schema tables, or rebuild canonical data into a fresh store and replace
    the active database; corrupt stores preserve the backup and fail.
  - [x] Port `hermes sessions optimize-storage [--no-vacuum] [--yes]`: report the compact
    layout as a no-op when the store has no expanded FTS tables, refuse a missing store, and
    refuse the expanded-FTS rebuild path until it is ported. Evidence:
    `sessions_optimize_storage::{compact_layout_reports_nothing_to_do,
    expanded_fts_layout_and_missing_store_are_reported}`.
  - [x] Port `hermes sessions optimize`: run `PRAGMA optimize` and `VACUUM` on the existing
    store, no-op when it is missing, and never create it. FTS-layout rebuilds and the live-writer
    force gate remain open.
  - [x] Port `hermes sessions rename <id|prefix> <title...>`: sanitize whitespace
    and control characters, cap the title, reject duplicates and persist through the session
    lease. Gateway/TUI title surfaces remain open.
  - [x] Port `hermes sessions pin|unpin|pinned`: positional session IDs (one or more) with a
    durable pin flag on session metadata, exact id/title/prefix resolution, table and JSON
    listings, and the stored title echoed on pin/unpin. Auto-archive exemptions, routing/media retention and gateway surfaces remain
    open.
  - [x] Port `hermes sessions delete <id|prefix> [--yes]`: resolve by exact id,
    title or unique prefix, confirm, take the session lease and delete messages, compaction,
    guard, started-tool, metadata and usage rows; deleting a pinned session warns instead of
    silently destroying the keep flag. Gateway/ledger refusals and routing/media cleanup remain
    open.
  - [x] Port `hermes sessions export --session-id <id|prefix> --format json|jsonl|md|html
    [--output] [--redact]`: resolve by exact id/title/unique prefix, open the stored session,
    reuse the transcript renderer, emit jsonl as one snapshot line per session with `--redact`
    applying the native provider-token/header redactor, support `--only user-prompts` for
    jsonl/json records and markdown/html prompt views, write jsonl/prompt/trace views to stdout
    with `--output -`, default to `sessions/exports/`, emit Claude Code JSONL traces with
    parentUuid chaining, the stored model/git branch/cwd and default redaction, and render
    QMD/Markdown with frontmatter (QMD `updated_at` follows the last message timestamp) and a
    verification SHA256. Bulk md/qmd exports accept `--older-than`, `--newer-than`, `--before`,
    `--after`, `--source` and `--title` filters plus `--dry-run`, write one file per session plus a
    `manifest.jsonl` (message count, format, SHA256, timestamp) and skip existing files unless
    `--force`. A single qmd export can `--delete-after-verified --yes`: the file digest and identity
    lines are re-checked before the session rows are deleted. Markdown exports carry the upstream
    frontmatter and SHA256 verification block, qmd/md refuse to overwrite without `--force`,
    output paths with spaces work, and metadata-only sessions export. Upload, lineage export, md
    deletion verification and the remaining filters remain open.
  - [x] Port `hermes sessions import [--from claude|codex] [path]`: discover Claude Code
    (`CLAUDE_CONFIG_DIR`-aware) and Codex CLI (`CODEX_HOME`-aware) JSONL logs, parse
    user/assistant text and tool markers, skip injected context wrappers and sidechains, merge
    consecutive same-role turns into a strictly alternating history (stubbing a leading assistant
    turn), infer the source from a path, offer a numbered picker or a non-interactive hint, and
    import the chosen conversation as an ordinary `cli` session with its cwd and a unique title.
    JSONL lines with invalid UTF-8 are decoded lossily instead of dropped. Foreign files are read
    only. The gateway-mediated import path and desktop browser remain open.
  - [x] Port `hermes refresh-prompts [--session] [--json]`: resolve one session or every
    session, count stored prompts, clear them so the next turn rebuilds from the current
    SOUL.md/skills/context, and report the scope/count/epoch. The upstream restart-surviving
    epoch and per-turn consumption remain open.
  - [x] Port `hermes sessions retitle-skills [--apply] [--limit]`: scan sessions whose user
    message carries a `/skill`/bundle scaffold, recover the typed instruction, derive a
    deterministic first-line title (dropping leading slash commands) from the first active user
    message only, dry-run or write it back, and dedupe colliding titles (`#2`, ...). The
    auxiliary-model title generator remains open.
  - [x] Port `hermes sessions recover --source <db> [--inspect-only|--output <db>] [--report]`:
    validate the source path, run the clean-open/integrity check and report canonical table row
    counts as JSON (stdout or a fresh report path), or rebuild the canonical tables into a fresh
    output database from a disposable copy of the source (columns intersected, no active DB
    replacement). The source bundle is fingerprinted before and after the copy and a change is
    refused, and the rebuilt database is staged beside its destination and renamed only after the
    copy succeeds. Usage refusals match upstream. Chunked progress, rowid-range salvage
    (`--allow-partial`), work-dir selection and the recovery verdict remain open.
  - [x] Port `hermes sessions repair-prompts [session_id] [--apply] [--json]`: report stored
    system prompts missing the `skill_manage` guidance, mark rows without a readable `tools[]`
    pin as unverifiable (the port does not persist tool pins yet, so a scan never auto-clears),
    and clear a targeted session's prompt as an explicit destructive override. Clearing makes the
    next turn rebuild and persist a healthy prompt. Evidence-based scan repair remains open.
  - [x] Report `hermes sessions stats`: total sessions (excluding archived rows when the flags exist), total stored messages, per-source session counts and database size, without loading content or creating the database.
  - [x] Map imported `reasoning`, `reasoning_content`, `reasoning_details` and `codex_reasoning_items` into replayed assistant messages per adapter (Chat Completions carriers and must-echo pad, Anthropic thinking blocks with per-route signature policy, Responses encrypted items).
  - [x] Import validated Python session model configuration as metadata.
  - [ ] Import multimodal content, sidecar-backed snapshots, `anthropic_content_blocks`/`codex_message_items` sidecars, Bedrock issuer stamps, and the remaining session columns (activity and compression state); migrate profile and configuration state.
  - [x] Preserve Python archive, auto-archive and pin flags as profile-local import metadata.
- [ ] **Model providers and routing.** Inventory every bundled provider and
  port authentication, adapters, streaming, mixed text and tools, retry and
  fallback, limits, usage, and error behavior. Compare request and event traces.
  - [x] Port `hermes migrate xai [--apply] [--no-backup]`: scan the merged config's model slots
    for xAI models retired on May 15, 2026, report each replacement (and the non-reasoning
    `reasoning_effort: none`), dry-run by default, and rewrite config.yaml in place after a
    timestamped backup. Agent-import migration and `migrate relay` remain open.
  - [x] Port `hermes approvals test <command>`: dry-run the verdict against the hardline
    blocklist, dangerous-pattern detection, the profile `command_allowlist`, and
    `approvals.mode: off` / `HERMES_YOLO_MODE`, with allow/ask/deny exit codes and JSON.
    User deny rules, normalized-command tracing and env-type isolation remain open.
  - [x] Port `hermes approvals suggest [--apply N[,M]] [--json] [--days] [--min-count]
    [--limit] [--db]`: scan stored terminal tool calls whose result is not a block/denial
    marker, classify them with the native dangerous-command guard, skip hardline and destructive
    classes, derive narrow command globs, rank recurring patterns, exclude existing
    `command_allowlist` entries, and merge selected proposals into config.yaml. Home-prefix
    folding and concurrent config writes remain open.
  - [x] Port `hermes moa list|delete <name>`: read named MoA presets (or a legacy flat
    section, or built-in defaults), print reference models, the aggregator, the default/active
    preset and the provider-billing mismatch note, and delete a preset while updating the
    default/active names and refusing the last preset. The interactive `configure` picker and
    `/moa` runtime remain open.
  - [x] Port `hermes model` show: print the configured default model/provider and the registered
    provider catalog with aliases and endpoints; `--refresh` notes that live catalogs and the
    interactive picker are not ported. Model switching, Nous login and catalogs remain open.
  - [x] Port `hermes debug share --local [--lines] [--no-redact]`: print the setup dump plus
    tails of the known logs with provider-token/header redaction. Uploading to paste/Nous and
    paste deletion remain open.
  - [x] Port `hermes monitoring status`: read `monitoring.*` and print health-export switches,
    metrics/diagnostics/log intervals, the OTLP endpoint and the content-safety scope; a live
    OTel exporter remains unported.
  - [x] Port `hermes insights [--days] [--source]`: overview sessions/messages/tokens/cost from
    the `session_model_usage` ledger and session metadata, per-model and per-platform
    breakdowns, tool-call counts from assistant tool-call payloads, skill-use counts from
    `skill_view`/`skill_manage` arguments, daily session-activity bars, hourly peak-hour counts,
    weekday counts, active-day and streak totals, the top sessions by tokens, and
    estimated/included/unknown cost-bucket counts. Actual-cost totals, JSON output and
    notable-session metrics beyond tokens remain open.
  - [x] Port `hermes usage [--provider] [--json]`: fetch the configured (or requested) account's
    quota windows and credits — OpenRouter credits/API-key quota with `resets` and usage totals —
    print the upstream block or stable JSON document, and exit 1 with one stderr line when no
    credential or fetch is available. Codex/Anthropic OAuth fetches, billing views, live pricing
    catalogs and a seed for older sessions remain open. The earlier local token/cost report is
    retained behind the port-only `--local` flag.
  - [x] Port `hermes cron create|add <schedule> [prompt] [--name] [--deliver] [--repeat] [--paused] [--paused-reason] [--timezone] [--grace-minutes] [--catch-up|--no-catch-up] [--wrap-response|--no-wrap-response] [--model] [--provider] [--base-url] [--pin] [--skill] [--script] [--no-agent] [--monitor-script] [--monitor-url] [--workdir] [--interpreter] [--continuity] [--failure-deliver] [--reasoning-effort]`:
    parse interval ('30m', 'every 2h'), one-shot ('in 30m' or an ISO timestamp), five-field cron
    and natural weekday/time phrases ('every monday 9am', 'weekdays at 9am', 'monday, wednesday
    at 2:30pm'), compute the first `next_run_at` in the profile timezone, and append a prompt-only
    job to `cron/jobs.json` atomically while preserving the array/`{"jobs": [...]}` shape.
    Six-field cron, skills/scripts/monitors, model pins and non-local delivery remain open.
  - [x] Port `hermes cron incidents [--state] [--json]` and `cron incidents ack <id>`: failed
    claim outcomes create durable incidents (`detected`), list/state filters and JSON expose
    them, and acking closes them. Error-signature dedup, alerting and resolution remain open.
  - [x] Port `hermes cron cancel <job> [--reason]`: release the job's durable claim with a token
    fence and record a `cancelled` terminal outcome plus the cancellation reason; live-process
    interruption remains open.
  - [x] Wire the upstream command aliases that appear in help for the ported commands: cron
    `add`/`rm`/`delete`/`history`, hooks `ls`/`remove`/`rm`, mcp `ls`/`rm` and fallback `ls`.
    Aliases of unported commands remain open.
  - [x] Port `hermes cron runs [job] [--limit]` (alias `history`): list durable claims, terminal
    outcomes and cancellations newest-first with job filtering. The upstream executions ledger's
    source, pid and running states remain open.
  - [x] Port `hermes cron status`: print due-run count, active-job count, the earliest next run
    ordered by instant with a 15-minute overdue warning, late/catch-up dispatches, the
    emergency-stop state and gateway pid liveness. Ticker heartbeat, runtime locks and external
    providers remain open.
  - [x] Port `hermes cron notepad <job> [list|get|set|delete] [key] [value]`: durable per-job
    key/value scratchpad in `cron/notepad.db` with 128-character keys, 16 KiB values and a 64 KiB
    per-job cap enforced inside one transaction; `cron remove` clears the removed job's keys and
    `cron run` prepends a non-empty notepad to the job prompt. Profile-zone timestamps remain open.
  - [x] Port `hermes cron doctor`: read-only checks over active jobs for failed last runs,
    delivery errors/unverified targets, late or catch-up dispatches, missed fires, missing or
    overdue `next_run_at` (15-minute grace), no-agent jobs without a script, missing or
    out-of-tree scripts, missing workdirs, invalid IANA timezones and unusable
    `grace_minutes`, exiting non-zero on findings. Gateway liveness, quota holds and incident
    records remain open.
  - [x] Port `hermes cron edit <job> [--schedule] [--prompt] [--name] [--deliver] [--repeat]
    [--timezone] [--grace-minutes] [--catch-up|--no-catch-up] [--wrap-response|--no-wrap-response]
    [--model] [--provider] [--base-url] [--pin|--unpin] [--skill] [--add-skill]
    [--remove-skill] [--clear-skills] [--script] [--no-agent|--agent] [--monitor-script]
    [--monitor-url] [--workdir] [--interpreter] [--continuity|--no-continuity]
    [--failure-deliver] [--reasoning-effort]`: resolve a job by exact id or unique prefix, update
    prompt/name/local delivery, reparse and re-display an edited schedule with a fresh
    `next_run_at`, re-derive the once/recurring repeat default unless `--repeat` is given, edit
    cron timezone/grace/catch-up/wrap knobs and model/provider/base-url pins, lock or release the
    current main model, replace/add/remove/clear attached skills, set/clear a script, no-agent
    mode, monitor source, workdir or interpreter, and toggle continuity or pin failure delivery/
    reasoning effort. Jobs resolve by id, unique prefix or name; timezone/grace validation follows
    the post-edit schedule kind; empty `--model`/`--provider`/`--base-url` clears the pin.
    Non-local delivery remains open.
  - [x] Port `hermes cron remove|enable|disable|pause|resume <job> [--at|--run-now]`: find a
    job by exact id/prefix/name, remove it, flip its enabled flag, stamp/clear the pause state or
    re-arm a completed one-shot at a timestamp/now, fill a missing `next_run_at` on resume, refuse
    pausing a finished job, and rewrite `cron/jobs.json` atomically under a create-new lock while
    preserving the array/`{"jobs": [...]}` shape. Delivery and live-run claims remain open.
  - [x] Port `hermes hooks list`, `hooks revoke <command>`, `hooks doctor` and `hooks test`:
    parse the `hooks:` config block, group hooks by event with matcher/timeout and the
    `shell-hooks-allowlist.json` consent state, remove a command's approvals atomically, check
    script presence/exec bit, allowlist status and mtime drift (also warned in `list`), fire
    hooks for a synthetic event payload (tool matchers, `--payload-file`, timeout and
    exit/stdout/stderr), and list configured outbound webhook targets with events, matcher,
    timeout and signed state. `doctor` additionally runs a JSON smoke test for allowlisted
    runnable scripts and skips it otherwise. Other valid hook events, parsed directives, secret
    scrubbing/process groups and webhook delivery remain open.
  - [x] Port `hermes webhook subscribe|add`, `list|ls` and `remove|rm`: refuse unless
    `platforms.webhook.enabled`, validate route names, update existing routes while keeping the
    stored secret/signature unless rebound, generate a secret, honor delivery-only/cron-job
    conflicts, mirror/script/chat-id fields, and write `webhook_subscriptions.json` atomically
    with mode 0600. `test` POSTs, gateway reception/signature verification, route-profile
    existence checks and cron-job reference resolution remain open.
  - [x] Port `hermes prompt-size [--platform] [--json]`: build the profile prompt offline,
    report system-prompt, skills-index and tool-schema byte/char totals, and group tool schemas
    by toolset largest-first. The port uses CLI-default toolsets for every platform; section
    tiers, per-skill tables and memory/user-profile attribution remain open.
  - [x] Port `hermes skin list|use|set`: list built-in and user `skins/*.yaml` names with the
    active marker, switch `display.skin`, and set one `#rrggbb` color (forking a `-custom` skin
    for built-ins and editing user skins in place). Rendering, full built-in palette forking,
    the live gateway watcher and CSS/branding remain open.
  - [x] Port `hermes pause [--reason]` / `hermes resume`: write or remove the profile `ESTOP`
    sentinel (honoring an operator sentinel at the fleet root), store the reason/engaged time,
    report still-paused/resumed/not-paused, hold `cron run`/`cron tick` dispatch while engaged,
    and refuse new gateway chat completions and `/v1/runs` creations with a paused reply.
    Kanban dispatch, interactive CLI/TUI turn gating and the paused-reply config string remain
    open.
  - [x] Port deprecated `hermes login` (prints the auth/model/setup redirect) and
    `hermes logout [--provider]`: clear a named or active/config provider's stored auth state,
    report `No auth state found` for missing state and `No provider is currently logged in`
    when no provider is selected. OAuth revocation and config-provider resets remain open.
  - [x] Port `hermes auth add <provider> --type api-key --api-key <key> [--label] [--priority]`,
    `auth list [--provider]`, `auth status <provider>`, `auth remove`, `auth reset [target]`,
    `auth priority <target> <n>` and `auth logout`: read the profile `auth.json` provider state
    and credential pool, add a manual API-key pool entry (canonicalizing provider aliases and
    reordering on `--priority`), print labels, types, accounts, priorities and pool
    exhaustion/cooldown state (with a reset hint in `list`) without secret values, remove a pool
    entry by index/id/label (cleaning the provider's `.env` key for env-sourced rows), clear
    `active_provider` and reset a matching `model.provider`/base_url on logout,
    clear exhaustion/error status for one or all credentials, reorder a credential and renumber
    priorities, and clear a provider's stored state through an atomic 0600 write. `auth refresh`
    validates OAuth-vs-API-key targets and refuses the refresh itself; `auth disconnect`/`upgrade`
    report their unported paths. OAuth add/refresh flows remain open.
  - [x] Port `hermes profile info <name>`: print a profile's `distribution.yaml` name/version,
    optional metadata and `env_requires` entries. Distribution install/update/export remain
    open.
  - [x] Port `hermes profile alias <name> [--name <alias>] [--remove]`: write or remove a
    `~/.local/bin` wrapper that runs `hermes -p <profile>`, rejecting command/profile-name
    collisions and invalid aliases, warning when the wrapper directory is not on PATH, and
    moving/removing the default wrapper on profile rename/delete.
  - [x] Port `hermes profile create <name> [--clone|--clone-all|--clone-from <name>]`: clone
    config.yaml/.env/SOUL.md/skills from the selected or named source, or copy the full profile
    state except session history, cron jobs, backups, snapshots and logs; `--description` writes
    profile.yaml and `--no-skills` writes the bundled-skill opt-out marker. Channel copying,
    import sync and automatic aliases remain open.
  - [x] Show a profile's `profile.yaml` description in `hermes profile show` when one is set,
    alongside path/display name/model (with provider)/gateway pid status/skill count/
    distribution manifest/alias/.env/SOUL.md fields.
  - [x] Show each profile's configured model in `hermes profile list` with gateway pid status,
    wrapper alias and `distribution.yaml` name@version columns, falling back to `—` when unset.
    Gateway supervision/multiplexer and unfinished-delete rows remain open. `profile use` switches
    the active marker and reports `Switched to: <name>`.
  - [x] Port `hermes profile describe <name> [--text <text>]`: read a profile's description from
    `profile.yaml` or write a user-authored one, preserving other top-level keys. Auto-generation,
    `--all` sweeps and the `[auto]` tag remain open.
  - [x] Port `hermes profile rename <old> <new>`: rename the profile directory, refuse a missing
    profile or existing target, carry the active marker and wrapper to the new name, and treat
    `rename default <display>` as a presentation-only display name (`profile.yaml`
    `display_name`) that `list`/`show` render. Session/routing identity migration remains open.
  - [x] Port `hermes profile delete <name> [--yes]`: remove a named profile's directory after
    confirmation, refuse the built-in default and missing profiles, and fall back to `default`
    when the deleted profile was active. Alias wrappers and clone/describe/rename remain open.
  - [x] Port `hermes fallback list|remove|check|clear`: normalize `fallback_providers` merged
    with the legacy `fallback_model` key and deduplicated by provider/model/base_url, render each
    entry, remove one entry from a numbered menu (folding legacy entries into
    `fallback_providers` and dropping the legacy key), check provider registration and credential
    presence (including inline `api_key` and `key_env`/`api_key_env`) without starting a session
    (with a JSON readiness document), and clear both chain keys after a confirmation (or `--yes`)
    while preserving unrelated blocks. The `rm` alias, live inference probes, the `fallback add`
    model picker and runtime chain remain open.
  - [x] Register the LM Studio, Meta Model API and Ramp Router provider profiles with upstream
    names, aliases, endpoints, credential variables and base-URL overrides; host inference keeps
    LM Studio on Chat Completions and Meta/Router on Responses.
  - [x] Register the chat-completions-compatible provider plugins (deepseek, fireworks, nvidia,
    huggingface, ollama-cloud, alibaba/alibaba-cn, zai, minimax/minimax-cn, xiaomi, novita,
    deepinfra, gmi, stepfun, upstage, arcee, nebius-token-factory, ai-gateway, nous, qwen-oauth,
    kilocode, opencode-zen/go and xai) with upstream names, aliases, endpoints, credential
    variables and base-URL overrides, and verify host-inferred wire modes (xAI Responses,
    MiniMax Messages).
  - [ ] Finish provider plugin data and quirks: model catalogs and default auxiliary models,
    DeepSeek thinking extras, LM Studio reasoning options, TokenHub effort, Vertex/Bedrock/Azure
    adapters, OAuth and credential-pool providers, model picker and capability tables.
  - [x] Send buffered Anthropic Messages requests and replay parallel tools.
  - [x] Persist and replay assistant text that accompanies a tool batch.
  - [x] Receive Anthropic text and fragmented tool arguments over SSE.
  - [x] Scope ambient Anthropic API keys to the official HTTPS API host and
    use an explicit Hermes key for custom endpoints.
  - [x] Add buffered generic OpenAI Responses requests, assistant text before function calls, and function-output replay.
  - [x] Stream generic OpenAI Responses text and replay completed function calls after a successful terminal event.
  - [x] Capture, persist, and replay encrypted Responses reasoning items (buffered and streamed) and request `include: ["reasoning.encrypted_content"]`.
  - [x] Send the generic Responses `reasoning: {effort, summary}` field and conditional `include` from `agent.reasoning_effort` (none/false disable, per-route effort clamping), retry reasoning-only turns with upstream's nudges, and replay reasoning that follows a function call by output index.
  - [x] Type non-completed Responses terminals (buffered and streamed) like upstream `_normalize_codex_response`: `incomplete` with `content_filter` is a provider block, other `incomplete` reasons (`max_output_tokens`) are truncation, `failed`/`cancelled` carry only the status (provider error body is never echoed); all fail the turn without dispatching calls, except: `max_output_tokens` truncation with visible text and no function call is continued up to 3 times (partials replayed as assistant messages, nudge from the second), and `content_filter` returns upstream's safety-filter reply (generic provider label). Open: reasoning-only truncation retry with reasoning off and a boosted output cap, keeping the partial on continuation exhaustion, and dropping the refused turn from history.
  - [x] Recover chat-completions and Anthropic output-cap truncation like upstream `turn_truncation.py` (shared `model/truncation.rs`): `finish_reason=length` / `stop_reason=max_tokens|model_context_window_exceeded` text turns are continued (fragment as assistant row plus the output-limit nudge, up to the 4-truncation ceiling, which keeps the stitched partial or the no-visible-text copy), reasoning-tag-only truncation ends the turn with the thinking-exhausted copy, a truncated tool call is retried up to 4 times with upstream's boosted `max_tokens` (never executed; refusal copy afterwards), and `content_filter`/`guardrail_intervened`/Anthropic `refusal` (with `stop_details`) return the safety-filter reply. Repetition guard ported separately (next item). Open: prompt-filled-window notice, Ollama/GLM suspicious-stop rewrite, content-filter fallback chain, reasoning-off retry (these adapters send no reasoning config), dropping the refused turn from history, and `max_completion_tokens` routing for the boost.
  - [x] Port upstream `agent/repetition_guard.py` (`model/repetition.rs`): `is_repetition_dominated` (line echo, 60-char window count, periodic run; 400-char minimum), `is_runaway_repetition` (also at most half distinct lines) and `RunawayStreamWatch`. A length-truncated text fragment that is repetition-dominated ends the turn with the `Response Stopped - Repetition Detected` copy before any continuation; a completed (`stop`/`end_turn`) buffered reply of 16,000+ chars that is runaway is discarded with the same copy; the chat-completions stream is cut mid-loop once the watch trips (checks from 16,000 chars, tail window 64,000). Upstream has no repeated-identical-tool-call guard in `agent/`, so none is added. The Anthropic text stream and the chat-completions `reasoning_content`/`reasoning` channel are watched too (a runaway cuts the stream with the same copy), and the completed-reply stop path also covers Responses (`runaway_stop_copy`). Upstream has no Responses stream watch and no repetition abort on the Codex incomplete continuation (only the stop path applies there), so none is added. The Anthropic thinking channel is watched too (see the thinking item below). Open: chat `reasoning_details` (ignored), stop-path check on streamed text (only buffered replies are joined), the interrupt-checkpoint `REPETITION_LOOP_INTERRUPTED` replacement (no interrupt checkpoints yet), `failure_reason`/`failure_retryable` result stamping (no turn-result fields exist).
  - [ ] Port Codex OAuth, endpoint routing quirks, issuer stamping and cross-model drop, compaction items, message-item id replay, cache controls, profile-declared effort vocabularies, `reasoning.context`, xAI and profile-reasoning routes, the `invalid_encrypted_content` retry ladder, and full request policy.
  - [x] Place Anthropic Messages `cache_control` breakpoints (system and last three, or the tool-cache layout on `api.anthropic.com`), honour `prompt_caching.cache_ttl` (`auto`/`5m`/`1h`/off) and the route policy.
  - [x] Clamp Anthropic Messages cache TTL via route overrides inferred from the endpoint.
  - [x] Share upstream's empty / thinking-only response ladder (`agent/turn_empty_response.py::recover_empty_response`) across chat-completions, Anthropic and Responses (`model/truncation.rs::EmptyLadder`): a completed turn with no visible text and no tool call (reasoning-only via `reasoning_content`/`reasoning`, Anthropic `thinking` blocks, or an inline `<think>` block, or an empty reply) is retried with a request-only suffix on the tail user/tool message, never stored: one tool-results nudge when the tail is a tool message (not for inline thinking), then up to two thinking-only completion reminders. Previously chat-completions sent empty-content replies on and Anthropic failed thinking-only `end_turn`. Open: budgeted empty-response retries with jittered backoff and the deterministic-empty guard, fallback provider on exhaustion, housekeeping-tool reuse of prior content, machinery-turn quiet exit and the `(empty)` sentinel (exhaustion still ends as the existing `model returned an empty response` error), truly empty replies after the ladder are not retried.
  - [x] Port Anthropic extended thinking (`model/anthropic/thinking.rs`, `reasoning_replay.rs`): `_thinking_kwargs` from `agent.reasoning_effort` (adaptive `thinking`+`display: summarized`+`output_config.effort` for Claude 4.6+/unknown Claude/Kimi with xhigh to max on the 4.6 family; manual `budget_tokens` plus `temperature: 1` and `max_tokens >= budget + 4096` for legacy Claude and compat models such as MiniMax; none for Haiku through 4.5; `disabled`/`between_tools`/omitted off per family; nothing when no effort is configured), the `interleaved-thinking` beta header when thinking is on, buffered and streamed `thinking`/`redacted_thinking` parsing with `signature_delta`, sanitised blocks stored as `reasoning_details` (plus joined `reasoning`) and the ordered `anthropic_content_blocks` sidecar for signed thinking interleaved with `tool_use` (replayed in stored order, tool inputs re-sourced from the calls), replay through the existing per-route `_manage_thinking_signatures`, and a `RunawayStreamWatch` on thinking deltas (a runaway cuts the stream with the repetition copy). `with_reasoning` is wired in `providers.rs`, `cron_run.rs`, `gateway.rs` (`gateway_thinking`) and `/model` switches (`ChatModel::set_name`). Open: reasoning display (no reasoning turn event exists; needs a `show_reasoning` config key, a reasoning channel on `TextOutput` for all three adapters and CLI rendering, so not done with the nudge port), the other `_COMMON_BETAS` and the Bedrock/OAuth betas, `thinking_timeout_guidance`, rejected-signature recovery, Bedrock-minted reasoning filtering, summary calls carry no thinking.
  - [x] Resolve profile `agent.reasoning_overrides` against the selected model for Responses requests.
  - [ ] Port the adaptive `auto` 1h upgrade, provider-name TTL overrides and routes, custom-provider `prompt_caching` capabilities, static system prefix splits, and the cache warmer.
  - [x] Infer supported native API modes from the selected provider URL.
  - [x] Emit normalized token usage for completed buffered provider replies.
  - [x] Emit normalized token usage for successful provider streams.
  - [x] Include normalized cache-read and cache-write counters in usage events.
  - [x] Report the 1-hour cache tier and reasoning tokens, price each call from a
    bundled official-docs subset, and accumulate durable per-session usage.
  - [x] Port `session_model_usage` (per-model breakdown split on mid-session
    model switches), gateway durable accounting through the CLI per-call path, and
    compaction-summary (`compression` task) auxiliary usage.
  - [ ] Port the remaining pricing routes (live catalogs, Bedrock, Fireworks,
    MiniMax, fast and served service tiers), actual cost, auxiliary usage for
    other tasks, and a one-time seed of `session_model_usage` for older sessions.
- [ ] **Agent behavior.** Port prompts, context assembly and compaction, memory,
  budgets, delegation, and recovery. Compare replay, ordering, and persisted
  results at public entry points.
  - [x] Send the selected profile’s SOUL.md in Chat Completions CLI turns.
  - [x] Send the selected profile’s SOUL.md in Anthropic Messages and Responses CLI turns.
  - [x] Port the built-in `memory` tool (add, patch, remove, batch `operations`) over the
    profile's `memories/MEMORY.md` and `USER.md`, with char limits, duplicate and
    threat scanning, and the frozen prompt snapshot after SOUL.md on all three adapters.
  - [x] Port `hermes memory status|off|reset`: built-in MEMORY.md/USER.md enablement and
    memory-tool availability, clearing `memory.provider` through comment-preserving config
    edits, and erasing the built-in stores with target selection, sizes and a confirmation gate.
    External provider setup and plugin status remain open.
  - [ ] Finish built-in memory: external memory providers (NFKC folding in the threat
    scan is ported). (Write-approval staging, `/memory` commands, the background-review delete gate
    and memory nudges are ported; see the background review item below.)
  - [x] Port the post-turn background review (`agent/background_review.py`) for interactive chat:
    `memory.nudge_interval` user turns / `skills.creation_nudge_interval` tool iterations
    (default 10 each, 0 disables), `auxiliary.background_review.{enabled,provider,model,base_url,
    api_key,key_env,api_mode}` (upstream default on; a route needs provider and model, then the
    reviewer replays a 24-message digest), upstream's memory, skill and combined review prompts,
    a detached reviewer restricted to `memory`/`skill_manage`/`skills_list`/`skill_view`, origin
    `background_review` on staged records (`[auto]` in `/memory` and `/skills pending`), the
    unattended memory patch/remove gate (always staged), skill delete refusal and
    read-before-write, background skill writes always scanned and re-scanned on approve, and the
    `Self-improvement review:` summary. Also ported: the API gateway (chat completions, streamed and
    buffered, and `/v1/runs`) reviews after a committed turn with one reviewer per session; a review
    that comes due while one runs is dropped, as upstream does;
    `/model` (and a gateway turn on a changed profile) moves the reviewer's main route; the fork's
    calls are recorded on the parent session under task `background_review`; and the fork's
    dispatch whitelist admits `read_file`/`search_files` when the parent has the file toolset.
    One-shot runs and cron do not review (upstream skips both). Outbound delivery of the summary
    stays disabled (stderr only). Open: reading skill files through `read_file` does not count for
    the read-before-write guard (the workspace cannot reach profile state),
    `auxiliary.background_review.{max_input_tokens,extra_tools,reasoning_effort}`, the managed
    local idle deferral queue and preempted-review requeue (no managed llama-server here), the curator ownership/pin/lock delete
    guards (deletes are refused outright), `/refine`, `display.memory_notifications`.
  - [x] Persist each session's assembled system prompt, reuse it on resume across the
    CLI, gateway (chat completions, runs) and cron, and import it from Python snapshots.
  - [ ] Port upstream's system-prompt rebuild conditions beyond a missing prompt (runtime
    identity lines, refresh epochs, compression rebuilds) and tool-array pinning.
  - [x] Configure the chat model-call budget through the selected profile or CLI.
  - [x] Compact long Chat Completions history: the `compression.*` trigger, the
    protected head and token-budget tail with intact tool pairs, the upstream
    summary request, and a durable replacement history that resumes without
    removing stored rows.
  - [x] Project eligible old generic tool results before the compaction window is chosen.
  - [x] Sample oversized compaction input with bounded prior summaries and ordered tool results.
  - [x] Ground the historical task snapshot in the latest redacted user turn being compacted.
  - [x] Add exact issue and pull request identifiers to the lean compaction anchor index.
  - [x] Insert the deterministic fallback summary when the summary request fails, abort on
    terminal failures, and persist the summary-failure cooldown and anti-thrash strikes per session.
  - [x] Port the remaining lean anchor categories (commits, branches, files, errors, handles, URLs)
    with upstream ordering, caps, noise filter and budget cut-off.
  - [x] Summarize old results of the terminal, read_file, search_files, write_file, patch, memory,
    todo_list and process_manage tools with the upstream per-tool stubs, refused-call and `FAILED`
    outcomes (including generic tools), and rebuild and persist the session system prompt at the
    compaction commit boundary.
  - [x] Read skill-scaffold user turns (`/skill`, bundle, auto-load) as typed in the anchor index,
    task snapshot, focus hint and fallback summary.
  - [ ] Finish context compaction: stubs for tools the port lacks (browser, web, delegate, execute_code,
    skill, vision, clarify, cronjob), duplicate-result back-references, image stripping and archive
    pointers.
  - [x] Classify summary failures by typed class and HTTP status carried from the provider adapters,
    retry once on the main model after a distinct `auxiliary.compression.model` fails, back off after a
    structural no-op, skip the summary call after two fallbacks in a row or a feasibility strike, and
    record usage for summary calls that fail after a response.
  - [x] Route `auxiliary.compression` to its own endpoint: non-`auto` named providers (`openai`, `anthropic`, `openrouter`, or any with a `base_url`), a distinct `base_url` and `api_key`/`key_env`, `api_mode` or URL-inferred api mode, and usage billed under the auxiliary model and endpoint, keeping the main-model retry.
  - [x] Named custom providers (`providers:` dict and legacy `custom_providers:` list) as the main model route (`model.provider`, CLI chat, gateway, cron) and as `auxiliary.compression.provider`: alias matching, `base_url`/`url`/`api`, `api_key`, `key_env`, `api_mode`/`transport`, default model, `extra_headers`, `enabled: false`, and upstream's key order and `no-key-required` placeholder.
  - [ ] Port the rest of the auxiliary provider registry (OAuth and pool providers, `key_cmd`, custom `extra_body`/TLS/`session_affinity_header`, `inherit_from` plugin tasks), and other auxiliary tasks.
  - [x] Send compaction summary requests through the Anthropic Messages and
    Responses adapters (upstream request body per api_mode, tool history as
    text on Messages) and compact gateway turns with the profile's
    `compression.*` settings.
- [ ] **Gateway, scheduling, and protocols.** Port session ownership, messaging
  adapters, gateway APIs, stdio and WebSocket JSON-RPC, ACP, cron, and PTY
  transport. Verify auth, framing, delivery, duplicate suppression, and restart.
  - [x] Port the native media-delivery path policy: strict mode, operator allow directories,
    cache-root allowlisting, the system/home/profile credential denylist, project `.env`
    refusal and the recency window. Remote sandbox fetch, Docker path translation, connector
    download roots and platform upload caps remain open.
  - [x] Port the durable delivery-obligation ledger store (`SqliteDeliveryLedger`):
    pending → attempting → delivered/failed/abandoned rows, the attempt cap, retry times,
    interrupted-row recovery and stale/terminal pruning. Owner-pid liveness, coordination
    claims, redelivery markers and backoff timers remain open; the router now records each
    attempt through `deliver_with`.
  - [x] Port the transport-independent delivery chunker in `hermes-gateway` (`chunking`)
    (`gateway/platforms/base_chunking.py` and its helpers): fence close/reopen with the
    language tag, retreat out of inline code spans and open Markdown links, move a table
    that fits to the next chunk or split between rows with header repetition, keep fenced
    pipes as code, `(1/3)` indicators, and UTF-16 measurement for Telegram. Also the
    `split_text_fence_aware` paragraph-atom and newline-preferred modes, `greedy_pack_blocks`,
    fence balancing and streaming-fence merging.
  - [x] List cron jobs from the selected profile without activating scheduling: name,
    schedule, repeat budget, next-run/overdue row (15-minute grace), delivery target, optional
    skills/script/monitor/no-agent/timezone/grace/workdir/interpreter rows, last-run status,
    dispatch timing, execution summary and delivery/fire warnings, with stable JSON and `--all`,
    plus a gateway-liveness or emergency-stop warning. The boxed banner, runtime-lock/heartbeat
    liveness and store-health probe remain open.
  - [x] Expand standard named schedules such as `@daily` into five-field cron expressions.
  - [x] Propose missing next-run recovery for normalized one-shot and interval jobs.
  - [x] Calculate uncached recurring cron grace for supported cadence cases.
  - [x] Recognize three-letter month and weekday names in supported cron expressions.
  - [x] Verify the stored occurrence of a supported numeric cron job before an explicit prompt-only run.
  - [x] Add persistent, explicitly released per-job claim groundwork; scheduler integration and Python recovery parity remain open.
  - [x] Add an explicit, opt-in `hermes cron tick` single pass: stale-claim recovery, grace and missed-run handling, durable claims, prompt-only execution, `jobs.json` outcome and advancement under a create-new jobs lock. No loop, daemon, delivery, or skills/scripts/toolsets; the Python ledger, quota/unreachable ladders remain open.
  - [x] Apply profile `cron.catch_up_missed` in an explicit tick, with per-job overrides and grace limits.
  - [x] Port `hermes gateway run`, `gateway start|restart|status|stop`: `run` writes a
    `gateway.pid` file and removes it on exit, `start` spawns a detached run and waits for the
    pid file, `restart` stops then starts, `status` prefers a live pid and otherwise probes
    `API_SERVER_HOST:API_SERVER_PORT/health`, and `stop` sends SIGTERM to the pid-file gateway
    and clears stale files. Service install and multiplexer topology remain open.
  - [x] Serve native gateway health routes and authenticated model listing.
  - [x] Serve authenticated, buffered chat completions for a plain-text user turn.
  - [x] Continue stored conversations through the authenticated session ID header.
  - [x] Stream authenticated gateway text replies from Chat Completions providers.
  - [x] Report prompt, completion, and total usage in gateway chat responses.
  - [x] Stream authenticated gateway text replies from Anthropic Messages and Responses providers.
  - [x] Apply the selected profile persona to authenticated gateway text turns.
  - [x] Cover fresh gateway request history ordering and failure semantics.
  - [x] Port gateway multi-message requests: system messages, client history,
    and validation errors.
  - [x] Port gateway implicit session IDs derived from the conversation fingerprint.
  - [x] Port server-side tool execution for gateway chat turns, with the
    profile model-call budget and `hermes.tool.progress` SSE events.
  - [x] Port gateway chat idempotency keys and `X-Hermes-Session-Key`.
- [ ] **Plugins, skills, and integrations.** Port bundled tools and plugins,
  media, execution backends, MCP, skills, and discovery catalogs. Verify
  permission and lifecycle behavior and the opt-in external Python bridge.
  - [x] Port `hermes plugins list|show|enable|disable`: discover top-level and one-level
    nested `plugins/*/plugin.yaml|yml` (and portable `plugin.json`) manifests, derive
    status from `plugins.enabled`/`plugins.disabled`, render table/plain/JSON listings,
    show key/emits/listens/settings, toggle the selection lists, and print a plugin's declared
    `config_schema` settings plus `requires_env` presence without a terminal, and report declared
    vs granted plugin capabilities including deprecated legacy `allow_*` gates, and show or set
    the unattended-update flag (`plugins.auto_apply`, clearing the check marker when enabled),
    remove a plugin tree (or just its symlink) while clearing selection aliases and entry
    settings, list/pause/resume plugin idle-task state files, and validate a plugin directory
    (manifest fields, requires_hermes/config schema/requires_env/capabilities shapes and a
    loadable entry, plain or JSON), and export a `hermes-pack.yaml` from git-installed plugins
    pinned to their HEAD commit and review a pack file (names, pinned SHAs, config seeds, skills,
    secret/reserved-key refusals) without installing. Bundled/entry-point plugins,
    install/update/search, pack install and catalog resolution, install metadata, provenance, the
    consent flow, security/dependency/isolation validation, idle-task scheduling and the settings
    writer remain open.
  - [x] List bounded profile-local skill metadata through the native CLI.
  - [x] Inspect installed profile-local skill metadata and preview without executing it.
    Upstream registry inspection remains open.
  - [x] Offer `skills_list` and `skill_view` (`--toolset skills`, gateway default) with
    progressive disclosure, linked files under the skill directory, enablement filtering and the
    persisted `## Skills` prompt index. Open: plugin skills, external/project skill roots, readiness env capture and preprocessing, the
    per-session catalog cache, and the hermes-agent help guidance.
  - [x] Offer `skill_manage` (create, targeted and full-rewrite patch, write_file, remove_file,
    delete; atomic batches with rollback; no-follow path and symlink protection; size and
    frontmatter validation; `skills.write_approval` staging; opt-in scan; `SKILLS_GUIDANCE`).
    Open: curator ownership/pin/lock guards, usage and audit ledgers, `skills.create_dir` and
    external roots, the skill linter and `skills_guard` scanner.
  - [x] Review staged skill writes in the interactive CLI: `/skills pending|approve|reject|diff|approval`
    (aliases apply, deny, drop, mode; `all` targets). Approval replays through the validated,
    symlink-safe `skill_manage` path. The gateway answers the same review for a buffered chat message
    `/skills ...` (gate-off notice, unknown-subcommand reply, 3000-char diff truncation).
    `/skills approval on|off` (CLI and gateway) persists `skills.write_approval` (verified after
    write) and gates the running session live. The gateway answers `/memory ...` the same way (shared memory review; `approval on|off` persisted and read back; upstream has no gate-off notice or diff there). Open: `hermes skills` hub subcommands (upstream has no pending CLI subcommands).
  - [x] Offer the profile's `platform_toolsets.cli` (default todo, clarify, memory, skills) in interactive `chat`
    when no `--toolset` flag is given. Open: file, terminal and web stay behind explicit flags.
  - [x] Port `hermes skills trust|untrust [path]`: append or remove a project root from
    `skills.trusted_project_dirs` (defaulting to the enclosing `.git` checkout), reading both the
    list and comma/newline string forms, and report how many project skills it unlocks.
    Project-skill loading in the runtime and hub browse/search/install remain open.
  - [x] Port `hermes skills opt-out [--remove]` / `opt-in [--sync]`: write or remove the
    `.no-bundled-skills` marker, noting that pristine-bundled removal and re-seeding are not
    ported.
  - [x] Port `hermes skills tap list|add|remove` over `skills/.hub/taps.json`: list custom
    GitHub sources, add `owner/repo` with an optional path, report duplicates and remove a tap;
    browse/search/install and the rest of the hub remain open.
  - [x] Port `hermes bundles [list|show|create|delete|reload]`: manage YAML skill bundles under
    `<profile>/skill-bundles` (or `HERMES_BUNDLES_DIR`, expanding a leading `~`), slugify names to
    slash commands, reject
    empty names/skills and existing bundles without `--force`, write atomically, keep the first
    bundle for a duplicate slug, skip malformed files, and show/list/delete/reload. Bundle
    invocation, gateway loading and hot reload remain open.
  - [x] Filter the local catalog by source and profile skill enablement.
  - [x] List configured MCP servers from the selected profile without contacting them, and
    `hermes mcp add <name> --url|--command [--args] [--env KEY=VALUE]` / `mcp remove|rm <name>`
    to write or delete one `mcp_servers:` entry while preserving the rest of config.yaml,
    including `--auth oauth|header` and `--connect-timeout`. Connection probes, tool
    discovery/selection, OAuth flows, presets and catalog installs remain open.
- [ ] **Client rewrites.** Port the TUI, dashboard, and desktop shell using the
  agreed Rust stack. Verify shared sessions, input, accessibility, terminal
  behavior, and recovery through normal entry points.
- [ ] **Packaging and operations.** Port supported install, update, repair,
  service, and uninstall flows for Linux, macOS, Windows, WSL2, and Android/Termux
  where applicable. Port release tooling, documentation, and evals.
- [ ] **Release verification.** Reconcile the inventory against the pinned
  upstream tree. Close all in-scope gaps and run end-to-end, upgrade, migration,
  rollback, safety, and performance checks on applicable targets.
  - [ ] Verify macOS Arm64 release builds and tests. PR CI uses the hosted
    macOS Intel runner after the Arm64 runner timed out waiting for capacity.

## Completion

The port is complete when every in-scope upstream capability has a ledger
entry with merged Rust implementation and verification evidence for its public
behavior. Track external services by their exposed contracts. Record any
required live validation as open until verified. Compare release builds for
startup, first streamed response, large-session resume, peak memory, and gateway
throughput. Verify that all accepted PRs are present on `dev/port`.
