# Parity ledger

Status begins at planned. Use implemented for locally verified Rust behavior and
verified for independently reviewed differential parity. Split each group into
individual feature rows as its contracts are inventoried. Attach the exact
upstream revision, fixture or test invocation, compared outputs, PR and review
for every verified row.

| Capability | Upstream reference | Acceptance evidence | Status |
| --- | --- | --- | --- |
| CLI turn, streaming, tool result, resume | `run_agent.py`, `agent/conversation_loop.py`, `hermes_cli/main.py` | Scripted model and tool, event order, transcript across processes | Planned |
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
