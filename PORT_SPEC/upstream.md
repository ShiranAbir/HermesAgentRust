# Upstream baseline

Use [Nous Research's Hermes Agent](https://github.com/NousResearch/hermes-agent/tree/403e21026342e4fb5856fee10926213e10b9e678)
at `403e21026342e4fb5856fee10926213e10b9e678`. This was the tip of `main`
at selection. The latest published release at selection was `v0.23.6`.
Record subsequent baseline changes explicitly. Keep the upstream checkout separate
from the Rust repository and verify its HEAD before generating parity evidence.

| Area | Upstream entry points and contracts |
| --- | --- |
| CLI and profiles | `pyproject.toml` installs `hermes`, `hermes-agent`, and `hermes-acp`. Follow `hermes_cli/main.py` for command and lifecycle dispatch, `cli.py` for the classic CLI, and `hermes_cli/` for config, credentials, setup, profiles, and session selection. |
| Agent | `run_agent.py` assembles `AIAgent`. The turn facade takes a session lease before `agent/conversation_loop.py`. Providers translate wire formats, and turn phases handle prompts, budgets, context, calls, tools, recovery, and completion. |
| Tools and execution | `model_tools.py`, `tools/registry.py`, and `toolsets.py` resolve the model-facing tool catalog. `tools/`, `approval/`, and `terminal_backends/` supply the runtime, approvals, and execution boundaries. |
| State | `persistence_assembly.py` opens profile-scoped capabilities. `persistence/sqlite/` provides the built-in backend. `hermes_state.py` exposes the existing session facade. |
| Gateway | `gateway/run.py` owns inbound routing, turn admission, delivery, and shutdown. `gateway/platforms/` supplies transport contracts, identity, delivery policy, and API endpoints. |
| Scheduling | `cron/scheduler.py` coordinates job claims, execution, restart, and delivery. |
| Clients | `tui_gateway/` provides gateway attach and JSON-RPC over WebSocket or stdio. `ui-tui/` implements the terminal client. `web/` embeds a PTY-backed TUI and provides dashboard routes. `apps/desktop/` provides the desktop client, and `apps/shared/` supplies shared client logic. |
| Extensions | `hermes_cli/data/plugin_api.json`, `hermes_cli/plugins_manifest.py`, `plugins/`, and `plugin-catalog/` describe hooks, packaging, shipped plugins, and externally installed integrations. `skills/`, `optional-skills/`, and `optional-mcps/` contain data and policy contracts. |
| Operations | `scripts/`, `apps/bootstrap-installer/`, `docker/`, `nix/`, and `.github/workflows/` describe installation, packaging, service supervision, and release checks. |
| Reference tests | `tests/contracts/`, `tests/conformance/`, `tests/e2e/`, `tests-js/`, `evals/`, and subsystem tests capture behavior and failure cases. |

The platform inventory includes Linux, macOS, Windows, WSL2, and Android/Termux.
Record executable and feature availability per target. Preserve attribution for
reused source, assets, fixtures, and other distributable materials.
