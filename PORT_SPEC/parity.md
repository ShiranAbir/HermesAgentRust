# Parity ledger

Status begins at planned. Use implemented for locally verified Rust behavior and
verified for independently reviewed differential parity. Split each group into
individual feature rows as its contracts are inventoried. Attach the exact
upstream revision, fixture or test invocation, compared outputs, PR and review
for every verified row.

| Capability | Upstream reference | Acceptance evidence | Status |
| --- | --- | --- | --- |
| CLI turn, streaming, tool result, resume | `run_agent.py`, `agent/conversation_loop.py`, `hermes_cli/main.py` | Differential comparison below, CLI event and failure tests, local contention test | Verified for the scripted slice in [PR #1](https://github.com/tomer362/HermesAgentRust/pull/1) |
| Session identity | `session_rules/session_ids.py` | Upstream interactive ID recognizer, exact spelling on SQLite round-trip, collision refusal, lock path isolation | Local parity and independent review recorded in [PR #2](https://github.com/tomer362/HermesAgentRust/pull/2) |
| Config, profiles, authentication, import, session lifecycle | `hermes_cli/`, `hermes_state.py`, `persistence/` | Precedence, profile isolation, ID preservation, rollback, restart | Planned |
| Providers, routing, context, memory, delegation | `agent/`, `providers/`, `plugins/` | Request and event replay, retry limits, cancellation, context and budget boundaries | Planned |
| Tools, approvals, execution backends | `tools/`, `approval/`, `terminal_backends/` | Catalog and result contracts, admission, capability scope, process cleanup | Planned |
| Gateway, adapters, service APIs, ACP, scheduling | `gateway/`, `tui_gateway/`, `acp_adapter/`, `cron/` | Identity, auth, framing, replay, duplicate delivery, job claims, restart | Planned |
| Plugins, skills, MCP, and catalogs | `plugins/`, `plugin-catalog/`, `skills/`, `optional-mcps/` | Discovery and install, lifecycle, permissions, inventory, compatibility worker | Planned |
| TUI, dashboard, desktop, and accessibility | `ui-tui/`, `web/`, `apps/` | Interaction flows, keyboard and terminal handling, shared session state | Planned |
| Packaging, releases, documentation and evals | `scripts/`, `docker/`, `nix/`, `website/`, `evals/` | Target install, upgrade, repair, rollback, distributions and benchmark evidence | Planned |

Record comparison failures and unavailable live credentials as open items.
Normalize nondeterministic values only where the underlying contract allows it.
Full parity requires reviewed evidence across the complete feature inventory.

## Scripted turn foundation

Use an explicit state directory for the Rust fixture profile. The CLI accepts
`chat -q TEXT --fixture PATH`, `--resume SESSION_ID`, and `--json`. Each fixture
step supplies a text reply as chunks or a batch of calls to the pure
`fixture_echo` tool. The transcript command exposes the logical fixture history.
The first-party Rust build uses the workspace's forbidden unsafe lint.

With the pinned Python checkout initialized via
`uv sync --locked --no-default-groups --group dev`, run the direct comparison
from the Rust checkout:

```sh
cargo build --locked -p hermes-cli
/path/to/hermes-upstream/.venv/bin/python tests/compare_scripted_turn.py \
  --upstream /path/to/hermes-upstream --rust-binary target/debug/hermes
```

The comparison runs the Python AIAgent with the OpenAI client and tool dispatch
scripted. It checks final response, ordered message content, tool call ID, name
and arguments, tool result, and persisted history across resume. Rust integration
tests also cover output event order, preservation of the prior history after a
fixture failure, and contention between two opens of the same session.

This slice commits a complete fixture turn in one transaction. Upstream commits
the user input and tool intent incrementally before external effects. Incremental
durability, interrupted-turn replay, and external tool dispatch are still
required. Transport-level token streaming, provider behavior, wire format
compatibility, and non-local session coordination remain in the ledger.

## Session identity

New interactive sessions use the pinned CLI's local timestamp and six lowercase
hex digits. The store treats session IDs as opaque text and retains imported or
previously created spellings. Lease filenames use a SHA-256 digest of the exact ID to avoid case folding,
injected separators, and path-length limits. Canonical UUIDs retain their
original lock filename for compatibility with earlier fixture builds. A new-session collision returns an error and leaves the existing rows
available for resume.

The comparison harness checks the new ID against upstream's recognizer and
interactive suffix width. SQLite tests cover existing UUIDs, upstream-shaped
IDs, and IDs containing a path separator. Gateway, cron, ACP, and API-specific
minting, old profile import, and session lineage remain separate features.
