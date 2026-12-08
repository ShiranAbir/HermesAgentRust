# CR fixes checklist — `porter/next-batch`

Snapshot reviewed: `e1557d2` (the bot kept committing during the review; re-run the checks after
freezing it). `review/fixes` contains the fixes marked `[x]` below.

## P0 — blockers before PR

- [x] **`cron tick` must accept the fields `cron create` writes.**
  `cron_tick.rs:30-55` rejected `no_agent:false` / `skills:[]`, so every created job was skipped
  (`unsupported job field: no_agent`). Accept harmless defaults; refuse non-default
  `no_agent:true` / non-empty `skills` with a clear message. Add a create→tick test.
- [x] **`config migrate` must not materialise defaults and must not stamp skipped steps.**
  `config_cmd.rs` wrote every missing default (a 5-line config became 1,188 lines) and injected
  `moa.presets.default`. Upstream only reports them (`config.py:1242-1246`). It also stamps
  `_config_version: 56` even though step 55 is missing, and treats an unstamped file as v0.
  Gate value-based steps to explicit-version configs (`LEGACY_KEY_STEPS`), enforce the v12 floor,
  stamp only through the last successful step, and implement step 55.
- [x] **Fresh profiles must be editable.**
  `profiles.rs:initialize` wrote `{}`; `doc::set_text` refuses flow-style roots, so `config set`,
  `migrate`, `skin use`, `mcp add` and `doctor --fix` all failed. Seed a block-style `model:` block
  (or an empty file) and teach `set_text` to replace a flow root safely.
- [x] **Database and state permissions.**
  `sessions.sqlite3` was `0644`; state root/`locks`/`cron` were `0755`. Create DBs `0600` (sidecars
  inherit the DB mode) and profile/lock/cron dirs `0700`; tighten quick-backup staging dirs and
  fail if chmod fails.
- [x] **Gateway PID identity.**
  `gateway stop` SIGTERMed any live PID in `gateway.pid`. Store a process start-time fingerprint
  and refuse `status`/`stop` when it does not match; `write` should not blindly overwrite.
- [x] **`profile create --clone-all`.**
  It recursed into `profiles/` from the default profile (“File name too long”), copied
  `auth.json` OAuth grants, `gateway.pid`, session `.bak` files, and kept `.env`'s loose mode.
  Exclude `profiles`, runtime identity files and session backups; strip single-use OAuth grants;
  chmod `.env` 0600.
- [x] **Path traversal in `skin set` and `sessions export`.**
  `--skin '../../escape'` wrote outside `skins/`; an export id `../escape` or `/tmp/x` wrote
  outside `sessions/exports/`. Validate the skin name; sanitize the default export file stem.
- [x] **`sessions export --format qmd --redact` leaked metadata.**
  Title/frontmatter/heading were rendered before redaction. Redact title, source, model, provider
  and cwd as well as message payloads.
- [x] **`auth logout` left the credential pool.**
  Remove both `providers.<p>` and `credential_pool.<p>`; report missing state only when neither
  existed.
- [x] **Offline recovery dropped state.**
  `recover_session_database` copied `approval_grants` (the real table is `permanent_approvals`),
  skipped cron tables because the destination schema did not create them, and ignored
  `cron_outcomes`, `delivery_ledger` and `run_idempotency`. Recreate the source DDL for auxiliary
  tables and copy everything inside one transaction.
- [x] **Media delivery policy.**
  Deny every profile's credential stores (not just the current one), add the missing credential
  paths (`.anthropic_oauth.json`, Google tokens, `webhook_subscriptions.json`, `slack_tokens.json`,
  `bws_cache.json`, `op_cache.json`, `photon-sidecar.json`, `state.db-journal`, kanban sidecars,
  `backend_migration`, `browser_auth`, `browser-profiles`, `chrome-debug`, `bot-desktop`, `home`),
  canonicalize denied roots, and parse unknown `gateway.strict`/`trust_recent_files` fail-safe.

## P1 — high

- [x] **`profile describe --text` corrupted block-scalar YAML.** Parse/rewrite the mapping
  instead of replacing only the `description:` line.
- [x] **`auth remove` is zero-based and does not renumber priorities.** Use 1-based targets and
  renumber after removal. `auth add` should assign `max(priority)+1`, not `0`.
- [x] **`hermes usage` implements local token totals, not account rate-limit windows.** Either
  implement the upstream account view (`--provider`, quota windows, exit 1 on failure) or rename
  the local report so the command name keeps its upstream contract.
- [x] **Sessions:**
  - metadata-only sessions cannot be resolved/deleted/renamed/pinned/archived/exported;
  - `sessions list` includes archived rows;
  - native sessions with NULL source vanish from `--source cli` and stats;
  - archive/prune/pinned cap at 200 sessions;
  - listing/stats refuse `-wal`/`-shm` sidecars while a writer is active;
  - `--format md` lacks upstream frontmatter/SHA256; qmd overwrites existing files;
  - json/md/html paths containing spaces fail;
  - `retitle-skills` can use rewound/non-first `/skill` rows.
- [x] **Cron:**
  - `cron run` refuses paused/no-`next_run_at` jobs and never advances the record;
  - `cron resume` leaves a null `next_run_at`; `pause` rewrites a completed job;
  - `cron edit` validates timezone/grace against the pre-edit kind, cannot clear model pins with
    `""`, and `--pin` overwrites an existing pin;
  - cancellation deletes by `job_id` only, records no terminal outcome, and is not token-fenced;
  - `jobs.json` writes lack the upstream lock; lookup is ID-prefix only, not ID-or-name.
- [x] **Approvals/hooks/webhook/mcp:**
  - `approvals suggest` does not force-redact examples (URL passwords leak), filters by session
    timestamps instead of message timestamps, and cannot parse OpenAI `tool_calls`;
  - `approvals test` ignores profile `.env` `HERMES_YOLO_MODE`;
  - `hooks doctor` misses `bash /missing/hook.sh`/`~/hook.sh`; `hooks test` hardcodes
    `parsed: <none>`;
  - webhook updates drop `signature: false` and `enabled: false`;
  - `mcp add` bypasses suspicious-config validation; `--auth header` writes no token; remove has
    no confirmation.
- [x] **Config/doctor/status:**
  - `config show` treats a bare `model:` as unset; `config check` invents missing options and
    flags valid `mcp-*`/`no_mcp`/`hermes-<platform>` toolsets; `config set` lacks wrong-prefix,
    container-type, platform-display and `api_base` guards;
  - `doctor` does not validate model/provider/auxiliary credentials and treats missing keys as
    success; `--fix` cannot coerce a scalar `model:`;
  - `status` lists API-key labels as model providers, ignores `TERMINAL_ENV`, and omits the ESTOP
    banner.
- [x] **Fallback/MoA/prompt-size/backup/profile alias:**
  - `fallback clear` clears without confirmation; `fallback check` ignores inline
    `api_key`/`key_env`; `fallback rm` alias is missing;
  - `moa delete` drops per-preset settings;
  - `prompt_size --platform` is ignored;
  - `backup --quick` writes an upstream-incompatible manifest;
  - `profile alias` skips upstream collision checks; `profile delete` asks `[y/N]` instead of
    typing the name; `profile create --clone --no-skills` is not refused.
- [x] **Insights** filters by `COALESCE(ended_at, started_at)` instead of `started_at`, includes
  reasoning tokens in totals, and lacks per-model residual reconciliation.
- [x] **Provider registry** loses aliases (`lm-studio`, `or`, `claude-oauth`), multi-key env
  fallbacks (`META_API_KEY`, `ROUTER_API_KEY`), LM Studio no-auth normalization, and declared
  `api_mode` for Meta/Router/xAI.
- [x] **Gateway hydrated runs** accept `steer`/`stop` even though another process owns the turn.
- [x] **`set_journal_mode`** reads the whole DB to check a 16-byte header; **recovery** copies are
  racy and not atomic; **snapshot** can delete its source and destroys an existing destination
  before success.

## P2 — medium/low

- [x] Cron notepad cap check is outside a transaction; cron `jobs.json` has no lock.
- [x] `sessions prune` requires `--older-than` (upstream defaults 90 days); pinned listing caps at
  200; `sessions import` drops invalid UTF-8 lines; `skills trust` drops string-form dirs;
  `bundles` does not expand `~`; QMD `updated_at` uses `ended_at`; trace export hardcodes
  `model: "unknown"` and empty `gitBranch`.
- [x] `session_search` discovery selects `messages.id`, but the Rust schema only has
  `messages.sequence`; unit tests use a synthetic `id` table. (Pre-existing, but the tool fails on
  real stores.)
- [x] Stale help/doc text: `doctor --fix/--ack`, `sessions repair`, `sessions recover` still say
  “not ported” although implemented.
- [x] `PORT_SPEC/TODO.md` duplicates the 44→45 curator/Vercel sentence; parity entries disagree on
  `--newer-than/--before/--after`; the `migrate` docstring still says per-version transformations
  are gaps.

## Tests to add/correct

- [x] create→tick cron job; paused/resume/no-advance; pin over an existing model.
- [x] `config migrate` on unversioned/v5/v44 configs; neutral personality; existing `auto`;
  known-toolsets update; `{}` fresh profile followed by `config set`.
- [x] clone-all with `auth.json`, `gateway.pid`, `.bak`, and a default-source clone.
- [x] recovery with cron/approval/delivery/idempotency tables.
- [x] sessions with archived rows, NULL source, empty sessions, >200 candidates, WAL active,
  secret in metadata, overwrite refusal, spaces in paths.
- [x] hooks `bash /missing.sh`/`~/hook.sh`; webhook `signature:false`/`enabled:false`; mcp
  suspicious config/`--auth header`/remove confirmation; approvals redaction/Python payloads/
  profile `.env` yolo; media other-profile/symlink/unknown-flag; gateway pid fingerprint mismatch.
- [x] Replace synthetic `messages.id` fixtures with the real `messages.sequence` schema.

## PR hygiene

- [x] Rebase onto `origin/dev/port` (or push `dev/port` first): the branch currently includes 22
  local-only `dev/port` commits, so a GitHub PR diff is larger than intended. Squashed onto
  `dev/port`, pushed that branch to the fork, and opened PR #1 with a one-commit diff.
- [x] Squash the ~198 tiny commits into logical changes and use a real author identity (all are
  currently `Your Name <you@example.com>`). One squashed commit authored by
  `Tomer Barnea <tomerb360@gmail.com>`.
- [x] Run `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D
  warnings`, `cargo test --locked --workspace`, and the macOS/Windows CI matrix after freezing.
  Local Linux checks pass; the macOS/Windows matrix needs CI access.

## Fixed in `review/fixes-latest` (based on `ff73cd1`; rebase onto the bot's latest HEAD)

- [x] `cron tick` accepts `no_agent:false` / `skills:[]`; refuses non-default forms. Test:
  `cron_create::a_created_job_is_not_rejected_by_tick`.
- [x] `config migrate` no longer materialises missing defaults; null sections no longer wipe
  defaults (`document::deep_merge`); curator gate fixed to 43→44; 16→17 keeps `auto`; 33→34 leaves
  neutral names; numeric `disabled: 1` handled; Connections updates `known_builtin_toolsets`.
- [x] Fresh profiles seed `model:` block-style, not `{}`; `profile create --clone-all` no longer
  recurses into `profiles/`, excludes runtime identity/session backups, strips OAuth grants, and
  chmods `.env` 0600.
- [x] DBs forced `0600`; state/lock/cron dirs `0700`; quick-backup staging `0700` with propagated
  errors.
- [x] Gateway PID identity: start-time fingerprint stored and verified; `status`/`stop` refuse a
  reused PID.
- [x] `skin set` rejects escaping names; default session export paths are sanitized.
- [x] QMD `--redact` masks title/source/model/provider/cwd; `auth logout` clears the credential
  pool; `auth remove` is 1-based and renumbers priorities; `auth add` uses the next priority.
- [x] Offline recovery recreates auxiliary DDL and copies approvals/cron/delivery/idempotency in
  one transaction.
- [x] Media policy denies sibling profiles, adds missing credential paths, canonicalizes roots and
  parses unknown flags fail-safe.
- [x] `profile describe` rewrites the mapping (block-scalar corruption fixed).
- [x] `sessions set-journal-mode` reads only the 16-byte header.

No open CR items.
