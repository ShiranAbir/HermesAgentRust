# Parity ledger

Track implementation order and merges in [the port checklist](TODO.md).
Status begins at planned. Use implemented for locally verified Rust behavior and
verified for merged behavior with parity evidence. Split each group into
individual feature rows as its contracts are inventoried. Attach the exact
upstream revision, fixture or test invocation, compared outputs, and merged PR
for every verified row.

| Capability | Upstream reference | Acceptance evidence | Status |
| --- | --- | --- | --- |
| CLI turn, streaming, tool result, resume | `run_agent.py`, `agent/conversation_loop.py`, `hermes_cli/main.py` | Differential comparison below, CLI event and failure tests, local contention test | Verified for the scripted slice in [PR #1](https://github.com/tomer362/HermesAgentRust/pull/1) |
| Session identity | `session_rules/session_ids.py` | Upstream interactive ID recognizer, exact spelling on SQLite round-trip, collision refusal, lock path isolation | Verified for the fixture CLI in [PR #2](https://github.com/tomer362/HermesAgentRust/pull/2) |
| Named profile selection and state isolation | `hermes_cli/main.py`, `hermes_cli/profiles.py` | Five differential selection cases, separate SQLite histories, linked-state denial | Fixture CLI evidence in [PR #3](https://github.com/tomer362/HermesAgentRust/pull/3) |
| Config, profiles, authentication, import, session lifecycle | `hermes_cli/`, `hermes_state.py`, `persistence/` | Precedence, profile isolation, ID preservation, rollback, restart | Verified one-session text import |
| OpenAI-compatible text turns | `agent/chat_completion_nonstream.py`, `agent/turn_response_intake.py` | Loopback HTTP request and resume compared to Python | Scoped adapter |
| Responses encrypted reasoning replay | `agent/codex_responses_adapter.py` (`_capture_encrypted_item`, `_replay_reasoning_items`, `_preflight_encrypted`) and `agent/transports/codex.py` (`_reasoning_fields` include) at `403e21026342e4fb5856fee10926213e10b9e678` | `provider::buffered_responses_replays_encrypted_reasoning_across_resume`, `provider::streamed_responses_replays_encrypted_reasoning_across_resume`; `tests/compare_codex_responses.py` and `compare_codex_responses_stream.py` compare replayed input and `include` across a resumed session | Implemented; generic route only, no issuer stamps, compaction items, or message-item ids |
| Responses reasoning controls | `agent/transports/codex.py` (`_resolve_reasoning`, `_reasoning_fields`), `agent/reasoning_effort.py` (`clamp_effort`, `codex_supported_efforts`), `hermes_constants.py` (`parse_reasoning_effort`, `resolve_reasoning_config`), `agent/turn_empty_response.py` (thinking-only retry hint) and `agent/codex_responses_adapter.py` (`_ReplayItem` ordering) at `403e21026342e4fb5856fee10926213e10b9e678` | `provider::responses_reasoning_fields_follow_profile_effort`, `provider::{buffered,streamed}_responses_keeps_reasoning_only_turns`, `provider::responses_reasoning_only_turns_fail_after_nudges_are_exhausted`, `provider::{buffered,streamed}_responses_replays_reasoning_after_call_by_output_index`; `tests/compare_codex_responses.py` (`--reasoning-effort`, `--scenario order`, `--scenario thinking-only`) and `compare_codex_responses_stream.py --reasoning-effort` | Generic route only; profile-declared vocabularies remain open, along with `reasoning.context`, xAI/profile-reasoning routes, or Codex backend |
| Anthropic extended thinking | `agent/anthropic_adapter.py` (`_thinking_kwargs`, `_supports_adaptive_thinking`, `_supports_xhigh_effort`, `_accepts_thinking_disable`, `_is_pre_thinking_haiku`, `THINKING_BUDGET`, `ADAPTIVE_EFFORT_MAP`), `agent/transports/anthropic.py` (`normalize_response`), `agent/anthropic_message_convert.py` (`_sanitize_replay_block`, `_replay_ordered_blocks`, `assistant_replay_carrier`) and `agent/chat_completion_helpers.py` (`_call_anthropic` thinking watch) at `403e21026342e4fb5856fee10926213e10b9e678` | `anthropic_thinking::{request_thinking_fields_follow_profile_effort_and_model,buffered_thinking_replays_in_order_across_the_tool_loop_and_resume,streamed_thinking_replays_in_order_across_the_tool_loop_and_resume,thinking_before_text_is_not_visible_output,live_thinking_loop_is_cut}` and `model::anthropic::thinking` unit tests | Loopback only. Gaps: reasoning display, only the interleaved-thinking beta is sent, rejected-signature recovery, summary calls carry no thinking |
| Buffered generic Responses turns | `agent/transports/codex.py`, `agent/codex_responses_adapter.py` at `403e21026342e4fb5856fee10926213e10b9e678` | `provider::codex_responses_preserves_preamble_and_replays_function_output`; `tests/compare_codex_responses.py` compares input conversion, tool schemas, normalization, and replay against the pinned transport | Implemented in scratch; buffered generic route only; failed, cancelled and other incomplete terminals are typed errors (`provider::responses_classifies_incomplete_and_failed_terminals`); `max_output_tokens` truncation with visible text and no function call continues up to 3 times, replaying each partial as an assistant message and adding the nudge from the second continuation (`provider::{buffered,streamed}_responses_continues_after_max_output_tokens`, `provider::responses_stops_continuing_after_three_attempts`), and content_filter returns the safety-filter reply with a generic provider label (`provider::responses_content_filter_returns_a_policy_reply`); gaps: reasoning-only truncation does not retry with reasoning off and a boosted cap, exhaustion errors instead of keeping the partial, and the refused turn is not dropped from history |
| Streamed generic Responses turns | `agent/transports/codex.py`, `agent/codex_runtime.py` at `403e21026342e4fb5856fee10926213e10b9e678` | `provider::streamed_codex_responses_*`; `tests/compare_codex_responses_stream.py` compares streamed input, terminal assembly, calls, and text with the pinned transport/assembler | Implemented in scratch; generic SSE slice |
| Context compaction (trigger, window, summary request, replacement history) | `agent/context_compressor.py` (`_compute_threshold_tokens`, `_find_tail_cut_by_tokens`, `_scan_window_handoffs`, `_build_summary_prompt`, `_summary_placement`, `_sanitize_tool_pairs`), `agent/model_metadata.py` (`estimate_messages_tokens_rough`), `agent/context_compressor_typed_input.py`, `hermes_cli/config_defaults.py` (`compression.*`) at `403e21026342e4fb5856fee10926213e10b9e678` | `crates/runtime/tests/compaction.rs`, `crates/cli/tests/compaction.rs`; `tests/compare_compaction_native.py` compares the Anthropic and Responses summary bodies with `build_anthropic_kwargs` and `_CodexCompletionsAdapter._build_responses_kwargs` over every compacting scenario; `crates/cli/tests/compaction.rs` and `gateway_compaction.rs` loopback tests; `tests/compare_compaction.py` runs the pinned `ContextCompressor` (lean mode) and `hermes compaction plan` over 16 transcripts and compares threshold, tail budget, token estimate, should-compress, window bounds, kept messages with summary placement, and the exact summarizer request (incl. iterative update) | Implemented for the default lean strategy on Chat Completions, Anthropic Messages and Responses (CLI and gateway turns); `legacy` tail mode, pre-summary pruning for tools the port lacks, duplicate-result back-references and archive pointers, input sampling above 160K chars, post-summary snapshot/anchor/recovery sections, timeouts for hygiene passes, micro and native compaction, images, system-prompt and tool-schema overhead in the estimate, the rest of the `auxiliary.compression` provider registry (`openai`, `anthropic`, `openrouter` and any `base_url` route with `api_key`, `key_env` and `api_mode` are ported through `crates/cli/src/auxiliary.rs`; keys and `OPENAI_BASE_URL` resolve through the profile `.env` then the process environment; an unknown provider keeps summaries on the main model), streamed Responses summaries, `prompt_cache_key`, and Responses reasoning controls on the summary call are open |
| Providers, routing, context, memory, delegation | `agent/`, `providers/`, `plugins/` | Request and event replay, retry limits, cancellation, context and budget boundaries | Planned |
| Tools, approvals, execution backends | `tools/`, `approval/`, `terminal_backends/` | Catalog and result contracts, admission, capability scope, process cleanup | Planned |
| Execution backend contract, registry and local backend | `terminal_backends/environment.py` (`BaseEnvironment` spawn/run/background/stdin/cwd/cleanup), `terminal_backends/backends.py` (`_ENV_BUILDERS`, `_REQUIREMENT_CHECKERS`), `terminal_backends/local.py`, `terminal_backends/process_registry*.py` at `403e21026342e4fb5856fee10926213e10b9e678` | `exec::backend::tests::{local_is_the_default,unported_and_unknown_backends_fail_explicitly}`; `exec::registry::tests::{start_poll_and_exit,kill_takes_the_whole_group,wait_times_out_then_sees_exit,output_is_capped_to_the_rolling_tail,scoped_views_share_processes_but_only_see_their_own,dropping_the_registry_kills_running_groups,prunes_oldest_finished_over_the_cap,decoder_holds_split_characters,slices_like_python}`; `config::terminal::tests::{defaults_to_local,reads_the_backend}`; the existing `terminal::*` tool tests pass unchanged | Implemented for the local backend, the backend registry keyed by `terminal.backend` and the background process registry; unported or unknown backends fail explicitly instead of falling back to local. Open: Docker, SSH, Modal, Daytona and Vercel Sandbox backends, requirement checks and unavailable-reason reporting, PTYs, persistent shell snapshots, notifications/checkpoints, and surfacing the reason in `doctor`/startup notices |
| Gateway, adapters, service APIs, ACP, scheduling | `gateway/`, `tui_gateway/`, `acp_adapter/`, `cron/` | Identity, auth, framing, replay, duplicate delivery, job claims, restart | Planned |
| Platform delivery chunking | `gateway/platforms/base_chunking.py` (`chunk_markdown_message`), `gateway/platforms/helpers.py` (`fence_state_after`, `table_row_start`, `table_rollback_point`, `table_header_to_repeat`, `TABLE_SEPARATOR_RE`), `gateway/platforms/base.py` (`truncate_message`, `utf16_len`, `_custom_unit_to_cp`) at `403e21026342e4fb5856fee10926213e10b9e678` | `hermes_gateway::chunking::tests::{short_and_exact_messages_stay_in_one_chunk,pathological_small_limits_terminate_and_keep_every_character,a_fence_reopens_with_its_language_tag,a_split_retreats_before_a_markdown_link,escaped_brackets_are_plain_text,a_table_that_fits_moves_whole,an_oversized_table_repeats_its_header_and_keeps_rows_once,a_split_never_strands_a_header_without_rows,paragraph_mode_respects_the_limit_unless_an_atom_is_oversized,newline_mode_balances_every_chunk,paragraph_boundary_keeps_head_plus_tail,atoms_keep_a_fence_whole,streaming_fences_merge_and_separators_follow_the_boundary,greedy_packing_keeps_blocks_whole}`; the tests port upstream `test_platform_base.py` and `test_platform_base_chunk_tables.py` cases | Implemented for the transport-independent chunker: fences, inline code, links, pipe tables, indicators, UTF-16 measurement, the paragraph-atom and newline-preferred modes, greedy packing, fence balancing and streaming-fence merging. Open: the inbound router, transport adapters, media fetch and the delivery ledger |
| Plugins, skills, MCP, and catalogs | `plugins/`, `plugin-catalog/`, `skills/`, `optional-mcps/` | Discovery and install, lifecycle, permissions, inventory, compatibility worker | Planned |
| TUI, dashboard, desktop, and accessibility | `ui-tui/`, `web/`, `apps/` | Interaction flows, keyboard and terminal handling, shared session state | Planned |
| Packaging, releases, documentation and evals | `scripts/`, `docker/`, `nix/`, `website/`, `evals/` | Target install, upgrade, repair, rollback, distributions and benchmark evidence | Planned |

Empty / thinking-only replies (`agent/turn_empty_response.py`) share `model/truncation.rs::EmptyLadder` across chat-completions, Anthropic and Responses: one post-tool nudge, then two thinking-only completion nudges, suffixed onto the tail message for that request only (`thinking_only_nudge::{thinking_only_replies_get_two_request_only_completion_nudges,the_ladder_ends_after_two_nudges_with_the_empty_response_error}`, `provider::{buffered,streamed}_responses_keeps_reasoning_only_turns` and the `model::truncation` ladder unit test). Gaps: paid empty-response retries with backoff, fallback provider, housekeeping reuse, machinery quiet exit, `(empty)` sentinel, reasoning display.

Chat-completions and Anthropic Messages truncation (`agent/turn_truncation.py`, `turn_response_check.py`) is shared in `model/truncation.rs`: text truncation continues with the output-limit nudge (up to 4 truncations, then the stitched partial or the no-visible-text copy; `length_continuation::{text_truncation_is_continued_with_the_output_limit_nudge,reasoning_only_truncation_continues_with_just_the_nudge,the_fourth_truncation_keeps_the_stitched_partial,a_ceiling_with_no_visible_text_explains_itself}`), thinking-tag-only truncation is not continued (`thinking_that_ate_the_budget_is_not_continued`), truncated tool calls retry 4 times with the boosted cap and then refuse (`truncated_tool_calls_retry_with_a_boosted_cap_then_refuse`), content_filter and Anthropic `refusal` return the safety-filter reply (`refusals_become_a_policy_reply`), and `model_context_window_exceeded` counts as truncation (`anthropic_context_window_stop_counts_as_truncation`). Streamed fragments are not re-joined, so the seam newline is emitted before the next attempt. Repetition guard (`agent/repetition_guard.py`, `model/repetition.rs`): a repetition-dominated truncated fragment aborts before continuation, a runaway completed reply (16,000+ chars) is discarded and the chat-completions stream is cut mid-loop, all with upstream's `Repetition Detected` copy (`length_continuation::{repetition_dominated_truncation_aborts_before_any_continuation,short_repetitive_truncation_is_still_continued,runaway_completed_reply_is_discarded_at_stop_scale,live_chat_stream_loop_is_cut,live_anthropic_stream_loop_is_cut,live_chat_reasoning_loop_is_cut,runaway_responses_reply_is_discarded_at_stop_scale}` and `model::repetition` unit tests; Responses has the stop-path discard only, as upstream watches no Responses stream and aborts no Codex incomplete continuation); upstream has no identical-tool-call guard. Anthropic thinking deltas are watched too (`anthropic_thinking::live_thinking_loop_is_cut`). Gaps: chat reasoning_details watch, failure_reason stamping, interrupt-checkpoint loop replacement, window-filled notice, Ollama/GLM stop rewrite, fallback chain on content filter, reasoning-off retry, refused turn kept in history, text already streamed before a cut tool call stays visible.


Record comparison failures and unavailable live credentials as open items.
Normalize nondeterministic values only where the underlying contract allows it.
Full parity requires verification evidence across the complete feature inventory.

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
tests also cover output event order, prior history and unanswered input after a
fixture failure, and contention between two opens of the same session.

Rust and upstream both save user input before the first model request. The
loopback differential reads both databases when the provider receives the
request. After a failed request, `chat --resume SESSION_ID --retry` reuses the
last unanswered user input without appending it again. A completed session
tail rejects this retry. This flag is a Rust CLI recovery entry point.

The runtime saves the fixture tool batch before invocation and each result
before its completion event. Retry reuses saved results and invokes only the
unfinished calls from that batch. Recovering an unrecorded fixture invocation
is safe because fixture tools have no external effects.

The runtime's external dispatcher contract commits one start checkpoint per
session before invocation. SQLite clears it and saves the result in one
transaction. If a session is reopened with the checkpoint still present,
retry saves a tool result with `effect_disposition: unknown` and the pinned
upstream's warning text, then continues with any calls that had not started.
This matches the unknown-effect result in `agent/replay_cleanup.py` while
using Rust's per-call checkpoint to distinguish started and queued calls.
The OpenAI-compatible adapter sends the warning as ordinary tool result
content. A SQLite integration test injects cancellation and a result commit
failure after a simulated effect, then verifies the model sees the original
call ID and warning and the effect runs once. Live production dispatch and
tool-specific reconciliation remain open.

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
minting and session lineage remain separate features.

`hermes import-session --source SNAPSHOT --session ID` reads one Python Hermes
SQLite snapshot with an immutable, read-only SQLite URI and imports ordered `user` and `assistant`
text rows into the selected Rust profile using the exact session ID. The importer refuses duplicate IDs and commits the full batch in one
Rust SQLite transaction. The importer rejects `-wal`, `-shm`, or `-journal` sidecars and reads
schema, session, and rows in one read transaction. `tests/compare_session_import.py`
creates a real store through pinned `hermes_state.SessionDB`, uses Python's
SQLite backup API to create the standalone input snapshot, and compares the
result with the Python transcript API and legacy schema rows. It also injects
a destination write failure after initial rows and verifies transaction
rollback, checks unsupported-row and duplicate refusal, and verifies source
directory entries and file bytes remain unchanged.
The importer decodes Hermes' reserved JSON string marker as the pinned reader
does. Completed tool batches preserve call IDs, names, JSON argument values,
assistant preamble, result text, and adjacent result order. The runtime
checks complete call and result ID sets when resuming a completed batch and
preserves ordered-prefix checks for in-progress checkpoint recovery. The
pinned differential verifies that out-of-order completed results survive
import and resume without replay. Malformed, orphaned, duplicate, and
incomplete tool batches are refused before destination writes.

`import-sessions --source SNAPSHOT --session ID --session ID` reads the
selected sessions through one immutable SQLite transaction. It acquires
destination leases in a consistent order and commits every session in a
single transaction. The differential verifies rollback on a mid-batch
failure, duplicate refusal, exact IDs, and selected-profile isolation.

Timestamps, reasoning, structured content, sidecar-backed databases, session
metadata, lineage, and profile migration remain open.

## Named profile selection

The fixture CLI resolves an explicit `--profile` or `-p` before a pinned launch
profile or the root's sticky `active_profile`. Each named profile has separate
SQLite and lock files under the Rust state root. `profile create`, `profile use`,
and `profile list` operate on that root. CLI tests cover missing saved profiles,
explicit override, and linked files and directories. Use a separate
`HERMES_RUST_HOME` for the Rust installation.

Run the direct comparison against the same upstream environment as the turn
comparison:

```sh
/path/to/hermes-upstream/.venv/bin/python tests/compare_profile_selection.py \
  --upstream /path/to/hermes-upstream --rust-binary target/debug/hermes
```

This verifies selection precedence and root layout for the fixture CLI. Profile
creation currently publishes the config marker atomically. Recovery from an
interruption before marker publication, the full upstream identity-marker and
tombstone rules, profile cloning, gateway lifecycle, launcher spelling, and
credential handling remain open. The Rust store rejects preexisting symlinks and reparse points and rejects
hard links on Unix. This scope assumes the Rust profile tree is owned by the
launching account. Concurrent hostile filesystem replacement and Windows hard
link detection remain open.

## Profile model settings

The CLI can fill missing flags from the selected profile's model ID, base URL,
and API mode. It accepts the pinned model ID and endpoint aliases. When both
`--model` and `--base-url` are explicit, profile defaults are skipped, so only
an explicit CLI `--api-mode` overrides URL inference. Otherwise CLI mode takes
precedence over configured `model.api_mode`; when neither is supplied, the
selected base URL determines the mode. Exact `api.anthropic.com`
and paths ending in `/anthropic` or `/anthropic/v1` use Anthropic Messages;
`api.kimi.com/coding` uses Messages as well. OpenAI's official API host family
and the pinned `api.x.ai`, `api.meta.ai`, and `api.router.com` hosts use
Responses. `api.actual.inc` and other generic endpoints use Chat Completions.
Host checks parse the URL and reject lookalike names and path-only host spoofs.
The existing fixture path stays independent of provider settings.

The Anthropic differential can launch through these settings with
`--from-profile` and compares the resulting request to the pinned adapter.
Implicit provider discovery, provider-defined endpoint defaults, managed
configuration, environment interpolation, and model inference remain open.

## Buffered generic OpenAI Responses

`--api-mode codex_responses` sends buffered requests to `<base_url>/responses`
with `store: false`, converted function schemas, and the generic Responses input
items. `HERMES_RESPONSES_API_KEY` supplies bearer authentication to compatible
endpoints. Ambient `OPENAI_API_KEY` is sent only to HTTPS hosts in OpenAI's
official API host family. Text output, assistant
text preceding a function-call batch, and ordered `function_call_output` replay
are supported. This is a generic Responses endpoint slice; it does not implement
Codex OAuth or Codex-specific connection/session headers.

Reasoning items that carry `encrypted_content` (buffered output or streamed
`output_item.done` / terminal output; `rs_tmp_` ids skipped) are stored on the
assistant message (`reasoning`, serialized only when non-empty) with their
output index, so they survive the session store and `--resume`. Replay emits
`{type: reasoning, encrypted_content, summary}` before the assistant text and
calls, drops `id`, deduplicates by id, and uses a `" "` follower for
reasoning-only text turns, as upstream does. A reasoning item that followed a
function call in the response is replayed after that call (each stored item
records how many calls preceded it, standing in for upstream's per-call
`_codex_output_index`). An assistant turn with empty text and no replayable
reasoning is omitted from the input, as upstream does.

Requests follow `_reasoning_fields` for the generic branch. The profile's
`agent.reasoning_effort` is parsed like `parse_reasoning_effort` (levels
`minimal` to `ultra`, `none`/`false`/`off`/`disabled` disable, the
`{enabled, effort}` mapping form, unknown values fall back to `medium`). Enabled
requests send `reasoning: {effort, summary: "auto"}` plus
`include: ["reasoning.encrypted_content"]`, with the effort clamped to the
nearest weaker level of the model's vocabulary (`codex_supported_efforts`,
Astra tiers, and no `reasoning` field for chat-era OpenAI models on
`api.openai.com`). A disabled request sends `reasoning: {effort: "none"}` and
`include: []` when the vocabulary has `none`, and only `include: []` otherwise.
A completed reasoning-only response is not committed: as in upstream's empty
response recovery, the request is retried with the tail user or tool message
suffixed by the completion nudge (preceded by the tool nudge when the last
message was a tool result), at most twice, after which the turn ends as an empty
response. Open: issuer/model stamping, `agent.reasoning_overrides`,
profile-declared vocabularies, `reasoning.context`, xAI and profile-reasoning
routes, compaction items, message-item id replay, the remaining empty-response
ladder (empty-retry budget, fallback), and the `invalid_encrypted_content`
retry ladder.

`provider::codex_responses_preserves_preamble_and_replays_function_output`
checks the request path, tool schema, preamble, function call, replayed result,
and final response against a loopback server. Additional integration cases
verify key isolation and reject an incomplete response containing a complete
function call. Buffered tool dispatch requires `status: completed`, completed
function-call status when present, and valid JSON arguments. The pinned differential compares
input conversion, schema conversion, normalization, and tool replay:

```sh
/path/to/hermes-upstream/.venv/bin/python tests/compare_codex_responses.py \
  --upstream /path/to/hermes-upstream --rust-binary /path/to/hermes
```

OAuth, reasoning controls and encrypted reasoning replay, request instruction
assembly, endpoint-specific field quirks, usage, automatic routing, retries and
fallback remain open.

With `--stream`, Responses text deltas are written as received. Tool calls are
assembled from the nonempty terminal output when supplied, or from finished
`response.output_item.done` items when a compatible endpoint omits it. Pending
argument fragments alone never become calls. They become dispatchable only after
a successful `response.completed` event. `response.failed`,
`response.incomplete`, SSE error events, and streams that end before the success
terminal fail the model call. The focused integration tests cover a text preamble
plus tool batch, pending calls missing from final output, omitted terminal output
with only some calls completed, successful answer, truncated stream, and failed
terminal event.
The differential uses the pinned `ResponsesApiTransport` and
`_CodexResponseAssembler` to compare request inputs, function schemas, normalized
calls, and final answer. Codex OAuth, issuer and endpoint behavior, reasoning,
encrypted replay, retry/fallback, and usage remain open.

## OpenAI-compatible text turns

`hermes --state-dir PATH chat -q QUERY --model MODEL --base-url URL` sends a
non-streaming Chat Completions request to an explicitly selected endpoint.
Set `HERMES_CHAT_COMPLETIONS_API_KEY` to supply a bearer token for that endpoint.
The adapter uses HTTPS or loopback HTTP and rejects redirects. It replays text
sessions and commits completed assistant replies to the selected Rust profile.
Use `--stream` to opt into text deltas over Server-Sent Events. A streamed
reply needs a successful stop frame before it can be persisted. Use `--fixture-tools` to expose the side-effect-free `fixture_echo` tool
in buffered or streamed mode. Keep that flag when resuming a tool session.
Mixed text and tool responses, production tools, model routing, and upstream configuration
and credential resolution remain separate features.

Run the differential comparison with the pinned upstream virtual environment.
Append `--stream` to exercise streaming and `--fixture-tools` to compare
tool invocation, result replay, and resume:

```sh
cargo build --locked -p hermes-cli
/path/to/hermes-upstream/.venv/bin/python tests/compare_chat_completions.py \
  --upstream /path/to/hermes-upstream --rust-binary target/debug/hermes
```

## Buffered Anthropic Messages

`chat --api-mode anthropic_messages --model MODEL --base-url URL` sends
buffered Messages requests. For the exact official HTTPS API host
`api.anthropic.com`, it accepts `HERMES_ANTHROPIC_MESSAGES_API_KEY` (preferred)
or `ANTHROPIC_API_KEY`. Custom Anthropic-compatible endpoints receive only
`HERMES_ANTHROPIC_MESSAGES_API_KEY`; the ambient standard key is withheld.
Explicit mode selection leaves prior Chat Completions invocations working. The
client uses the pinned model output-token table, native tool schemas, and
ordered tool-result blocks in the following user message.

### Anthropic prompt caching

Messages requests carry `cache_control` breakpoints as upstream's
`apply_anthropic_cache_control` and `build_prompt_cache_plan` place them in the
native layout (`agent/prompt_caching.py`, `anthropic_prompt_cache_policy` in
`agent/agent_runtime_helpers.py`). Without a tools array on a gateway, the
system prompt becomes a single marked text block and the last three history
messages carry the rest (four markers; without a system prompt, the last four
messages). A user turn becomes a marked text block, a tool result carries the
marker on its `tool_result`, and a tool-calling turn marks its text block, else
its last `tool_use`. Consecutive tool results merge into one user message and
keep their own markers. On the exact host `api.anthropic.com` with tools, the
tool-cache layout applies: the last tool and the last two completed
transactions are marked (the system prompt is not, since no static prefix
exists), with ends of tool runs and ordinary turns selected as upstream's
`_completed_transaction_endpoint_indexes` does. Compaction summary requests
stay unmarked, as upstream's one-shot rule leaves them.

Caching is on for `api.anthropic.com`, any Claude model behind an
Anthropic-wire gateway, and MiniMax M2 on `api.minimax.io` / `api.minimaxi.com`;
off for MiniMax-M3 and every other model. `prompt_caching.cache_ttl` accepts
`auto` (default), `5m`, `1h`; false, null, `off`, `none`, `no`, `disabled`
turn caching off, and unknown values keep `5m`. `1h` writes `{"type":
"ephemeral", "ttl": "1h"}` and is clamped to `5m` for Qwen models. `auto`
starts on 5m, as upstream's adaptive start tier does.
`tests/compare_anthropic_messages.py` places upstream's plan on the same
transcript, with and without a persona, buffered and streamed. Rust unit tests
hand-derive the tool-cache layout, merges, TTL clamp and disabled routes.

Endpoint-inferred Anthropic Messages routes apply `route_ttl_ceilings` to
explicit hour markers. Overrides resolve by the canonical Anthropic or MiniMax
label and then hostname.

Open: the `auto` upgrade to 1h after a 5-minute idle gap and machine-paced
source detection, named-provider overrides and provider-profile
ceilings, provider-name based routes (provider `anthropic`/`minimax`, Bedrock),
per-model custom-provider `prompt_caching` capabilities, the static system
prefix and session-prompt boundary splits, scaffold splitting, and the
keep-alive warmer.

`tests/compare_anthropic_messages.py` compares two loopback requests, a
parallel tool batch, and a multi-block text response against the pinned
`AnthropicTransport`. The Rust fixture checks the request path and headers.
Automatic endpoint selection, OAuth, and thinking,
and live service validation remain open.

OpenAI-compatible buffered and streamed replies and buffered Anthropic
replies preserve assistant text alongside the tool batch. SQLite stores
the text with the recorded calls, including across interrupted tool runs.
Existing transcript rows without preambles remain readable. The terminal
shows the preamble before tool output and separates it from the committed
response. Anthropic comparisons cover text preceding native tool blocks.
Anthropic's interleaved text and tool ordering requires separate support.

With `--stream`, Anthropic text is emitted as it arrives and tool arguments
are decoded from block fragments. The adapter requires `message_stop` before
committing the reply or dispatching its tools. The shared response byte limit
applies to the stream. The loopback comparison exercises sequential blocks
and parallel calls. A Rust test closes the stream after the tool stop reason
and confirms the call does not run. Stream retries and provider fallbacks
remain open.

## Tool configuration CLI

`hermes tools list|enable|disable --platform` reads and writes `platform_toolsets.<platform>`
through the registry's toolset names, validates unknown names, preserves comments, and reports
the port's default CLI toolsets (todo, clarify, memory, skills) when no explicit list exists.
The bare command and `--summary` print enabled toolsets per known platform. Evidence:
`tools_cli::{list_shows_the_ported_toolsets_and_default_enablement,
disable_and_enable_write_the_platform_list_and_keep_comments,
explicit_platform_lists_are_respected, unknown_toolsets_and_post_setup_are_refused,
summary_and_bare_command_report_enabled_toolsets}` and `tools_cmd` unit tests. Upstream
sources: `hermes_cli/subcommands/tools.py` and
`hermes_cli/tools_config_mcp.py::tools_disable_enable_command`. Open gaps: the interactive
configuration UI, provider post-setup hooks, upstream platform-scoped toolset restrictions,
MCP `server:tool` targets, bundle expansion and `agent.disabled_toolsets` stripping.

## Clarify tool

The native `clarify` tool mirrors `tools/clarify_tool.py`: 1–5 questions per call, at most
four choices, 8,000-character choices, blank-choice and shape refusals with upstream wording,
the first choice marked `(Recommended)` (a lone choice is untouched), redacted display copy
that maps a picked label back to the raw choice, and result JSON carrying
`answered`/`skipped`/`unanswered` plus `outcome` and an optional `notice`. The interactive CLI
renders numbered choices, an `Other` free-text row, comma-separated multi-select tokens, and
treats EOF as a cancelled form. Without a prompt the tool returns upstream's
`Clarify tool is not available in this execution context.` Evidence:
`clarify::{schema_matches_upstream_limits,validation_rejects_upstream_shapes,
recommended_label_is_added_and_stripped,result_reports_answered_skipped_and_unanswered,
unanswered_and_notice_are_reported,missing_prompt_returns_the_unavailable_error,
prompt_answers_are_used}` and `interactive_chat::clarify_prompts_on_stdin_and_returns_the_answer`.
Upstream source: `tools/clarify_tool.py` at the pinned commit. Open gaps: the gateway
blocking clarify queue (inline buttons and text fallback, authority checks, timeout and
interrupt withdrawal), the TUI form, the human-input observer hook, and one-shot/automated
surfaces.

## Native todo toolset

Use `chat --toolset todo` to expose the pinned upstream's `todo_list` schema.
The selected toolsets feed both the OpenAI-compatible provider request and
runtime dispatch. Session-local updates produce revisioned snapshots in
ordinary tool results. A later call restores the newest usable snapshot
paired to a Todo tool call in that session.

The pinned `tools/todo_tool.py` differential covers replace, merge, priority
ordering, nesting, rejected-write rollback, reads, and authoritative clears
across CLI process restarts. It also checks session isolation and rejects calls
to the disabled toolset. The provider integration test verifies that the
advertised schema and resulting tool response are sent over the normal API
path.

```sh
cargo build --locked -p hermes-cli
/path/to/hermes-upstream/.venv/bin/python tests/compare_todo.py \
  --upstream /path/to/hermes-upstream --rust-binary target/debug/hermes
```

The Rust CLI enables this toolset explicitly while provider defaults and tool
deferral remain open. Context-compaction injection, the tool-call bridge,
client revision events, and permissive coercion for out-of-schema argument
types remain open.

## External tool approval

The runtime asks the dispatcher for approval of the exact external call and
session after persisting intent and before emitting a start event or writing an
execution checkpoint. A dispatcher with no approval channel defaults to refusal.
The runtime persists a paired JSON error with `effect_disposition: none` before
reporting the call blocked. Approval in progress is cancellable and a queued
call asks again on retry. A recorded refusal survives retry alongside ordinary
tool results.

This matches the default unattended refusal and explicit denial behavior
exercised by the pinned Python `tests/tools/test_request_tool_approval.py`, and
the blocked-result contract in `agent/tool_executor.py`. Rust integration
tests exercise a refusal followed by an approved invocation, a model-provided
approval flag, cancellation before execution, and a resumed session without an
approval channel. Rust supplies its own refusal wording.

The shared runtime approval service takes a handler-owned request and a trusted
async prompt. An affirmative one-time answer allows the current call. A session
answer caches the handler's tool and rule pair for the live conversation. Hosts
bind the service to one profile and session and drop it when the conversation
closes. A timeout withdraws the prompt and produces a no-effect refusal distinct
from explicit denial and an absent channel. A handler can restrict the choice to
one-time approval. The service rejects a wider grant for such requests.

Compare `approval/gate.py::_run_approval_gate` and `approval/prompt.py` at the
pinned revision. `cargo test --locked -p hermes-runtime --test approval`
checks once, session cache hits, scope isolation, unanswered timeout, and
unavailable or denied prompts. The reference tests run with
`python -m pytest -q tests/tools/test_request_tool_approval.py
tests/tools/test_approval_answer_allowlist.py`. Rust keys session grants by tool
and rule and rejects an out-of-scope answer from the transport.

Permanent grants are exact tool and rule pairs in the selected profile's SQLite
store. A handler can allow an `always` answer and the runtime requires that grant
to commit before returning approval. `hermes --profile NAME approvals list`
shows stored grants and `hermes --profile NAME approvals revoke TOOL RULE`
withdraws one. New decisions read the store directly, so revocation takes effect
in a running process. A permanent decision does not create a second session
grant. The pinned Python implementation stores `command_allowlist` in YAML and
also records a session grant for an `always` decision. Migration of those
entries is pending.

`cargo test --locked -p hermes-sqlite --test approval_grants` covers reopening
the store, using the grant in another conversation of the same profile, scope
limits, and immediate revocation. Compare the pinned Python tests in
`tests/approval/test_approval_profile_config_paths.py`,
`tests/approval/test_permanent_allowlist_live_reload.py`, and
`tests/approval/test_permanent_allowlist_reconcile.py`. The gateway prompt
transport is ported (see Gateway tool calls); the CLI prompt, other production
external tools, and tool-specific scope rules remain open.

`hermes --profile NAME approvals policy` reads the profile's `config.yaml` and
reports the normalized approval mode, timeout, and unattended settings without
opening SQLite. Rust preserves upstream's YAML 1.1 boolean handling for the
mode fields, including distinct plain and quoted `off` values for unattended
settings. Timeout durations clamp to the upstream platform limit and negative
values become zero before being handed to a Rust wait.

```sh
cargo build --locked -p hermes-cli
/path/to/hermes-upstream/.venv/bin/python tests/compare_approval_policy.py \
  --upstream /path/to/hermes-upstream --rust-binary target/debug/hermes
```

The nine cases compare against the actual `approval/context.py` getters for
each case. Rust reports invalid YAML as an error. Full configuration precedence,
YAML merges, and remaining policy fields remain open.

### Approval settings on workspace writes

Workspace `write_file` and `patch` resolve their approval in a single-query
(`chat -q`) session in the order of `approval/gate.py::_run_approval_gate`:
`HERMES_YOLO_MODE` (`1`, `true`, `yes`, `on`) or `approvals.mode: off` approve,
then `approvals.single_query_mode` approves or refuses. `smart` and `manual`
behave alike here, as upstream's gate does outside command scanning. A refusal
persists a no-effect result before the tool starts.

Rust diverges deliberately: upstream's file tools gate only `~/.ssh/config` and
shell startup files (`tools/file_tools_write_guards.py::
_check_approval_required_write`) and write ordinary workspace files without
asking. Rust refuses ordinary writes unless a setting approves them, and
hard-denies `.ssh` and the startup filenames regardless of settings. Rust words
its own refusal. `hermes chat` without `-q` is interactive and prompts on the
terminal (see "Interactive chat"); the gateway prompts on streamed requests and resolves buffered
ones from `approvals.unattended_mode`. An explicit `cron run` resolves them
from `approvals.cron_mode`, which upstream evaluates ahead of a platform marker
(`approval/gate.py::_unattended_contexts`). Rust cron runs expose no workspace
tools yet, so the wiring is covered by unit tests of the mode selection.

### Interactive chat

`hermes chat` without `-q` (or `--retry`) is a minimal line-oriented session,
not upstream's prompt_toolkit TUI. It reads one user turn per stdin line (blank
lines skipped), streams each reply, keeps one session across turns (`--resume`
continues an existing one), and ends at EOF, `/exit` or `/quit`. A `> ` prompt
is printed to stderr only when stdin is a terminal, so piped stdin works for
tests and scripts. A failed turn prints `Error: ...` to stderr and the session
continues. Ctrl-C cancels the running turn.

Workspace `write_file`/`patch` and flagged `terminal` commands prompt with the
classic CLI's plain `input()` surface (`approval/prompt.py::_ask_human`, strings
from `locales/en.yaml`): the `DANGEROUS COMMAND` header, a `[o]nce | [s]ession |
[a]lways | [d]eny` menu (`[o]nce | [d]eny` when the handler grants one call
only), `o/once`, `s/session`, `a/always` answers, anything else (including an
empty line) deny, and the `Allowed once`, `Allowed for this session`, `Added to
permanent allowlist`, `Denied` confirmations. EOF at the prompt prints
`Cancelled` and blocks the call. `approvals.timeout` bounds the wait; on expiry
the `No answer in 5 minutes` notice prints and the call is blocked as timed
out. `always` persists a per-profile grant (`approvals list`). yolo and
`approvals.mode: off` approve without asking, as in the gateway path.

```sh
cargo test --locked -p hermes-cli --test interactive_chat
```

Slash commands (`src/slash.rs`, `src/slash_registry.rs`, `src/interactive.rs`):
the registry is the upstream `COMMAND_REGISTRY` copied whole, so aliases, unique
prefix expansion (`/hel` runs `/help`), the `Unknown command /x - nothing was
sent.` hint with the `difflib` close match, the ambiguity notice and the
gateway-only notice match `process_command`. Ported, with upstream strings from
`locales/en.yaml`:

- `/help [filter|skills]` renders the boxed header and `-- Section --` rows
  (`usage:` and `alias for` suffixes, the Context and Background sub-groups) for
  the ported commands only; `/help skills` always reports no skill commands.
- `/new [title]` and `/reset`: a fresh session ID, empty history, reset
  per-session approval grants, and a system prompt rebuilt from the current
  memory and persona. `now`, `--yes` and `-y` are removed wherever they occur
  among the arguments, case-insensitively. A valid title is sanitized, checked
  for duplicates, queued until the first message creates the session row, and
  then saved; invalid, empty-after-cleanup, or conflicting titles start the
  session untitled with the upstream warning.
  `/clear` does the same and prints the fresh-start line (and clears a terminal).
- `/history`: the boxed conversation view with 400-character previews, tool
  messages collapsed into `[Tools]`, and the tool-call count for text-less
  assistant turns.
- `/usage`: the session token table from the durable `session_metadata` totals
  (`Input`, `Output`, reasoning subset, prompt/completion/total, API calls,
  duration). `Current context` is a `~` estimate of the compacted history
  against `model.context_length`. `/usage reset` reports an unknown subcommand.
- `/compress` (alias `/compact`): the bare form summarizes the whole compacted
  history now (no threshold, no failure cooldown), saves the compaction, rebuilds
  the system prompt, and prints the upstream headline, `Approx request size`
  line and note for the compressed, fallback, aborted, refused and no-op
  outcomes. Fewer than 4 messages or no turn yet prints the upstream notices.
- `/model` (no arguments) prints the configured model name. `/model <name>`
  switches the model name on the current route; `--provider <slug>` (custom
  `providers:` / `custom_providers:` entries, then the built-ins `openrouter` and
  `anthropic` with upstream's aliases `openai` (legacy alias of openrouter), `claude`,
  `claude-code`; the key comes from `OPENROUTER_API_KEY` / `ANTHROPIC_API_KEY`, a missing
  one is refused, `OPENROUTER_BASE_URL` overrides the endpoint) rebuilds the client on that entry's
  endpoint, key, headers and api mode (`--provider` alone uses the entry's `model`);
  `reset` rebuilds on config.yaml's `model.default` / `model.provider` (a no-op notice
  when already there); `--once` restores the displaced route after the next turn;
  `--session` is explicit session scope; `--global` persists `model.default` and
  `model.provider` through `profiles::set_config_value` (a rebuilt route also writes
  `model.base_url` / `model.api_mode`, replacing the old provider's, and a built-in target drops a
  stale inline `api_key` / `key_env` / `api_key_env`, as `model_selection_config_updates`), which re-reads the edit with the
  real parser before writing (a failure keeps the switch session-only and says so).
  A first switch with no configured `model.default` / `model.provider`, or
  `model.persist_switch_by_default: true`, persists, as `resolve_persist_behavior` does. Output is `Model switched`, the `Provider:` line and
  the scope line; a non-`--once` switch records the model and route (`provider`,
  `base_url`, `api_mode`, never a key) in the session row's `model` and `model_config`
  (both the nested `gateway_runtime` and top-level shapes), and the next user message
  carries upstream's `[Note: model was just switched from A to B via P. ...]` prefix,
  API-local: `ChatModel::set_api_note` prefixes the newest user message in each request of
  that turn only and the stored transcript never holds it.
  The system prompt is not rebuilt (upstream keeps it across a switch). Gaps: `--reasoning`,
  `--refresh`, `--runtime`, the picker, provider slugs beyond openrouter/anthropic, the
  context/capability summary lines and the expensive-model confirmation are open. `ChatModel::set_name` keeps the endpoint and key of the current
  route.
- `/approvals` prints `Approval mode: <mode> (persistent profile setting).`;
  `/approvals manual|smart|off` persists `approvals.mode` in the profile
  `config.yaml` (in-place text edit that keeps comments; flow and block mappings;
  an unsupported shape reports `Failed to save approval mode`) and re-reads the
  effective mode; other values print the usage line. Managed-scope policy is open.
- `/status` prints the `Hermes CLI Status` block: session ID, path, title, model
  with the provider (`unknown` when none is configured), a `Reasoning:` line when
  `agent.reasoning_effort` / `reasoning_overrides` configure one for the model, approvals,
  a `Context:` line once a turn has run (`N% left · used / window tokens used`, where
  `used` is the same rough estimate `/context` makes, not a provider-reported count),
  created, last activity (the REPL start time; no stored activity stamp), lifetime tokens
  and `Agent Running: No`. The yolo-bypass line, the reasoning display suffix and the
  egress section are open.
- `/yolo` flips an in-memory session bypass, as upstream's `_toggle_yolo` does for
  `approval.gate._session_yolo`: it prints `YOLO mode ON/OFF` and skips the dangerous
  command prompt and the external-tool prompt for the rest of the session, below the
  hardline floor. A `HERMES_YOLO_MODE` truthy through the profile `.env` or process
  environment prints the "locked ON" notice instead. Nothing writes the environment.
  `/new` and `/resume` start with the bypass off. Gaps: the bypass is not persisted in
  session metadata or restored on resume, the state word has no ANSI color, and the
  `/status` yolo line is open.
- `/memory [pending|approve|reject|approval]` follows `handle_pending_subcommand` for
  memory: the `memory.write_approval = on|off` state plus pending list, `reject <id|all>`
  deleting `<profile>/pending/memory/<id>.json`, `approval <on|off>` persisting
  `memory.write_approval` in `config.yaml` (comment-preserving edit), and the usage and
  unknown-subcommand lines. With `memory.write_approval` on (read when the store loads),
  the memory tool stages every well-formed write to `<profile>/pending/memory/<id>.json`
  and `approve <id|all>` replays the payload (`apply_memory_pending`) then deletes the
  record. The gate is re-read from `config.yaml` on every call (so `/memory approval on`
  applies mid-session); writes are dry-run validated (limits, threat scan, matching)
  before staging, and patch/remove records pin `matched_entry`, which `approve` checks
  is still present. Background-review writes carry origin `background_review` (`[auto]`); the memory store re-reads
  its entries from disk before each write so a review write is never overwritten. Gaps: batch pins
  are computed against the pre-batch entries only.
- `/version` and `/v` display the Rust package version and build target.
  Python release channel, install type, and Git metadata remain open.
- `/title [name]` prints the active session ID and title, or sanitizes and saves
  a unique title in `session_metadata`; before the first message it queues the
  title in memory and applies it after the session row is created.
- `/resume <target>` resolves exact ID, exact title, or a unique ID prefix, then opens an existing profile-local session with
  `SqliteSession::open(..., resume=true)`, so the target's SQLite session lease
  is acquired before any live REPL state changes. The target's stored prompt
  (or a prompt rebuilt from its legacy memory snapshot) is prepared first. On
  success, the REPL swaps the session and prompt, starts a new duration clock,
  clears pending title/agent state and workspace read baselines, resets the
  current tool approval context and memory snapshot, scopes terminal process
  management to the target ID, and binds in-memory approvals to that ID. The
  old process registry remains alive under the REPL root, so its processes keep
  running but are hidden from the target and become visible again if switching
  back to their owning session.
  Missing, locked, or prompt-unreadable targets leave the active session in
  place; missing IDs do not create a metadata/transcript row. Opening a missing
  target can still create its per-ID lock file through the existing session
  opener. The root registry kills its tracked child process groups when the
  REPL exits, matching the current registry's drop behavior.
- `/context` and `/ctx` estimate prompt, tool-schema, and conversation tokens
  from the active session. The display uses a bounded gauge and rough counts.
  Expanded skill and toolset tables and provider usage anchors remain open.
- `/quit` and `/exit`: `--delete` / `-d` removes the session's rows (messages,
  compactions, guard, started tool, metadata, per-route usage); any other
  argument prints the upstream notice and keeps the session open.

```sh
cargo test --locked -p hermes-cli --test slash_commands
cargo test --locked -p hermes-cli --test slash_status_model
cargo test --locked -p hermes-cli --test session_system_prompt
```

Gaps: `/resume` accepts unique prefixes for Rust IDs as well as Python local IDs.
Title prefixes remain open. It does not display the recent-session picker or accept a numbered choice,
and does not redirect a compression-lineage head to the transcript-bearing tip.
Startup and in-REPL resume both use the Rust store's current row-level history.
- `/undo [N]` and `/retry` port `cli_session_mixin.undo_last`/`retry_last` over
  `SqliteSession::rewind_user_turns` (upstream `rewind_user_turn` /
  `rewind_in_transaction`): the Nth-from-last user message and every later row get
  `messages.active = 0` (rows stay for audit; every load and count reads active rows
  only), N clamps to the oldest rewindable turn, and in the same transaction a
  `started_tools` checkpoint whose call was removed is dropped,
  `message_count`/`tool_call_count` are recounted and `rewind_count` increments. Token
  and cost totals and `session_model_usage` are real spend and stay untouched.
  `/undo` prints upstream's `undo_ok_*`/`undo_remaining` texts, `/retry` prints
  `Retrying: "..."` and sends the removed user message as a new turn; the empty-history,
  no-user-message, failure and `Invalid count` texts match `locales/en.yaml`.
  Compaction: a user turn inside the compacted prefix (`covered`) is not rewindable,
  so `/undo`/`/retry` print `... history was not changed: target user message is no
  longer in session history` (upstream's `RewindTargetUnavailableError` text) instead
  of upstream's compaction-carrier split that keeps the handoff scaffold; turns after
  the boundary rewind normally and the compaction stays valid. Gaps: no composer
  prefill (the line REPL only prints the backed-up text), no destructive-slash
  confirmation, no memory-provider `rewound` hook, file-checkpoint rollback hint or
  friction recording, no media/non-text retry check, and no user;user alternation
  repair when addressing turns.
Every other registry command prints a notice and is not sent to the
model, notably the model picker, expanded `/context all`, `/save`, `/rewind`, `/branch`,
and the rest. `/compress here [N]`, a focus topic and `--preview`
are rejected. `/usage` omits the rate-limit and account blocks, the Compressions
and Prompt cache rows and the live prompt-token figure; the compress token
estimate counts the transcript only (upstream adds the system prompt and tool
schemas). The destructive-command confirmation modal for `/new`, `/clear` and
`/undo` is not ported (the commands run directly), `/clear` prints no banner or
tip, `/help` omits the tip, multi-line and editor hint lines, and exiting prints
no `Goodbye` or resume summary. Slash output goes to stderr under `--json`.
Also not ported: the prompt_toolkit panel callback, spinner pause, input
history, and multi-line input; the prompt shows only the handler's description
(upstream also prints the raw command line); the human wait is not excluded from
the turn deadline (an interactive turn has a one-hour deadline instead).

A late approval answer typed after the timeout notice is read as the next user
turn. This is deliberate: the upstream `input()` fallback leaves its read thread
blocked and so swallows the next line, but the classic CLI uses the
prompt_toolkit panel callback, where the timed-out panel is gone and later
input becomes a normal message, which is what this port does.

`hermes --profile NAME approvals import-allowlist --source CONFIG.yaml` copies
the upstream profile's `command_allowlist` (`approval/gate.py::
_read_permanent_allowlist`) into the Rust per-profile grant store as
`command_allowlist` grants, in one transaction and idempotently. Upstream
silently ignores a malformed list; Rust rejects it and names the entry: a
non-list, a non-string item, or a blank item. A list that old `config set`
serialized as a string is recovered. Imported grants are stored and revocable
with `approvals list` and `approvals revoke command_allowlist ENTRY`. The
`terminal` tool consults them at approval time (see below).

```sh
cargo test --locked -p hermes-cli --test write_approval
cargo build --locked -p hermes-cli
/path/to/hermes-upstream/.venv/bin/python tests/compare_approval_write_gate.py \
  --upstream /path/to/hermes-upstream --rust-binary target/debug/hermes
```

The fifteen differential cases compare approve versus refuse against the actual
gate for each case.

### Terminal tool (foreground and background, local backend)

`--toolset terminal --workspace DIR` (and `platform_toolsets.api_server`
listing `terminal` explicitly) expose upstream's `terminal` tool
(`tools/terminal_tool.py::TERMINAL_SCHEMA`, toolset `terminal`, `toolsets.py`).
Commands run through `bash -c` (or `sh`) with the workspace as cwd; `workdir`
must be an absolute directory inside the workspace. Evidence: upstream
`_plan_execution` argument rules (non-string command, non-positive timeout,
default 180 s, foreground cap 600 s), `terminal_tool_result.py::
finalize_foreground_result` (envelope `output`, `exit_code`, `error`,
`approval`, `exit_code_meaning`), `tools/results.py::truncate_head_tail`
(50,000 characters, 40 percent head, exact notice text), and
`terminal_backends/environment.py` (`[Command timed out after Ns]`, exit 124).
Output is ANSI-stripped and redacted line by line with the existing
read-file credential masking.

Approval follows `approval/gate.py::check_all_command_guards`: the hardline
floor blocks unconditionally (even with `HERMES_YOLO_MODE` or `approvals.mode:
off`); yolo/`off` approve; then a permanent rule or imported `command_allowlist`
entry matching the command text approves, either exactly or, when the entry
holds `*?[`, as an `fnmatchcase` glob, unless the command is compound
(`approval/floors.py::_matching_permanent_allowlist_entry` with a full port of
`_has_allowlist_shell_operator`, `_evaluates_quoted_subscript` and
`approval/detection/ansi_c.py`, in `terminal/allowlist.rs`); an allowlist match
approves the whole command, as upstream's `_allowlisted`; otherwise each finding
is approved by its pattern key or a legacy regex-derived key of
`_approval_key_aliases` (generated into `terminal/aliases.rs`), every finding
must be covered, and the scan-incomplete key is never pre-approved, with
upstream's `approval` note; otherwise a streamed gateway turn prompts through the existing
approval gate and unattended contexts resolve from `single_query_mode`,
`unattended_mode`, or `cron_mode` with upstream's BLOCKED wording. Clean
commands run without a prompt, as upstream. A call is an external effect, so
it uses the start-tool checkpoint: an interrupted command is recorded with an
unknown-effect result and never replayed.

Process handling: each command is its own process group; the group is killed
(SIGKILL via the `rustix` safe API) on timeout, on cancellation, and when a
pipe holder outlives the shell.

Background processes (`terminal/background.rs`, `terminal/process.rs`; upstream
`tools/terminal_tool_background.py`, `terminal_backends/process_registry.py`,
`tools/process_manage_tool.py`): `background: true` runs the same approval flow
as foreground (hardline floor, allowlist, prompts, unattended modes) before the
spawn, then starts the command in its own process group and returns upstream's
`{output: "Background process started", session_id: "proc_<12 hex>", pid,
exit_code: 0, error: null}` plus `approval` and the silent-background `hint`.
`timeout` above 600 s without `background` is promoted to a background process
(`promoted_from_foreground` note), as upstream. The `process_manage` tool ships
with upstream's exact schema and the actions `list`, `poll`, `log`, `wait`,
`kill`, `write`, `submit`, `close`, `handoff`, with upstream's result shapes
(`not_found`, `exited`, `timeout` with `process_running` and `timeout_note`,
`killed` with `completion_reason` and `termination_source`, `already_exited`,
`output_cut`, paged `log` with `total_lines` and `showing`), unique-prefix
session ids (`4dae` resolves `proc_4dae...`, minimum four characters), output
ANSI-stripped and redacted, `TERMINAL_TIMEOUT` (default 180) as the wait default
and cap, and the error texts `session_id is required for <action>` and
`Unknown process action: <x>. Use: ...`. Caps follow upstream: 200,000-character
rolling output buffer, 64 tracked processes (oldest finished pruned), finished
entries listed for 1,800 s after start. `kill` sends SIGTERM to the group, then
SIGKILL after one second, and reports exit code -15 as upstream. The registry
is owned by the CLI session's tool set (dropping it at exit SIGKILLs every
group still alive, including members that kept the pipes after the shell
exited). The gateway instead holds one registry for its lifetime, shared by
every request: a request's tool set gets a view scoped to its session id, which
is stamped as each process's `owner_task_id`. As upstream's
`session_action_allowed`, poll/log/wait/kill/stdin on an id owned by another
session answer the same `not_found` as a miss, `list` shows only the caller's
processes, and a caller or process with no identity is trusted. The gateway
kills every group on SIGINT/SIGTERM shutdown (tests: `gateway_tools.rs`
`background_processes_outlive_requests_and_are_scoped_to_their_session`,
`gateway_shutdown_kills_background_processes`). Stdin actions report upstream's no-stdin
errors, since background processes run with stdin on `/dev/null` and this port
has no PTY.

```sh
cargo test --locked -p hermes-cli --test terminal
cargo test --locked -p hermes-cli --bin hermes terminal
```

Gaps against the pinned upstream:

- Background gaps: `notify` and `heartbeat` are accepted but, as upstream does for
  a session that cannot receive async completions, report `notify_unsupported`
  (no notification, watch pattern or heartbeat delivery exists in this port);
  `persist_on_release` is refused because processes end with the tool set; the
  wait/poll auto-notify promotion, `acknowledge`, interrupt and steer release of a
  wait, subagent `handoff` (returns upstream's not-a-subagent error), the
  `session_scoped` list flag and task-id/session-key lineage matching (ownership
  is the gateway session id only; `/v1/runs` upstream uses a fresh session key per
  run, here the stored session id owns), the crash-recovery checkpoint
  `processes.json` (upstream re-attaches detached pids after a restart; this
  port kills every group on shutdown instead, so nothing survives to recover),
  the 7-day retained-result store, systemd scopes, and the `A && B &` rewrite
  are not ported. A restarted gateway answers `not_found` for old ids. `pty=true` falls back to pipe
  mode with a `pty_note` (no PTY), trailing-`&` auto-backgrounding still refuses
  with upstream's guidance text, and non-local backends (docker, ssh, modal, ...)
  are absent.
- No persistent cwd or environment between calls, no sudo password plumbing, no
  environment scrubbing of the child, no spill file for output beyond the capture
  window (the window keeps head and tail; omitted counts are approximate for
  multibyte text), no command-aware env-dump redaction, no failure hints or
  verification evidence, no plugin output-transform hook.
- Dangerous-command detection is a reviewed subset of `approval/detection/
  patterns.py` adapted to the regex crate (no lookaround): the hardline floor and
  the POSIX `DANGEROUS_PATTERNS`, shell `-c`/`eval` payload recursion, and
  interpreter `-c`/`-e` flags. Not ported: the Windows tier, Hermes-store and
  sqlite rules, osascript classification, NFKC and `$'..'` normalization, the
  parser budget and scan-incomplete finding, deny rules (`approvals.deny`),
  runtime self-delete and sudo-stdin floors, smart (guardian) approval, and
  quote-aware command positions (matching over-approximates, so quoted prose can
  be flagged). Session grants are keyed by pattern key; `always` answers are
  stored as `terminal` grants.
- The default `hermes-api-server` bundle does not imply `terminal` yet; list it
  explicitly. `chat` has no interactive prompt, so `chat -q` resolves flagged
  commands from `approvals.single_query_mode`.
- The conditional file-tool hints upstream appends to the description are not
  rewritten.

## Workspace file creation

`chat --toolset file --workspace PATH` advertises `write_file` for UTF-8
files. The selected profile must
authorize single-query writes with `approvals.single_query_mode: approve` or
`approvals.mode: off`. Scope refusals still apply in either mode. The tool
validates the target before approval and enters the existing external-effect
checkpoint before the first filesystem change.

The writer uses an opened parent capability, stages bytes under the reserved
`.hermes-stage` directory and verifies the staged bytes. New files publish with
a hard link that fails if the destination already exists. New Unix files begin with
owner-only permissions. A filesystem must support hard links for this writer.
A crash may leave a staging entry, which remains outside model scope.
When a parent is missing, the writer creates it one component at a time
after approval and reopens each directory without following links.
`dirs_created` indicates the parent path was ensured, as in pinned Python.
An interrupted write can leave an empty parent directory.

`tests/compare_write_file.py` compares written bytes, byte counts, verification,
and paths with pinned `write_file_tool`. The fixture CLI checks default denial,
an operator-approved creation, read-back, protected scope and no-clobber behavior.
The differential covers existing and missing parents. Lint diagnostics,
interactive approval, and tool-specific crash reconciliation remain open.

Candidate JSON, YAML, and TOML are validated before approval and filesystem
effects. The YAML check parses events, preserving custom tags and multiple
documents. The JSON check rejects nonstandard constants in new files. The
creation differential covers valid and invalid candidates in each format, and
the Rust fixture test confirms invalid content cannot create its parent directory.
Rust uses its own syntax refusal wording, and existing-file lint comparison
remains open.

Before approval, the writer also refuses the read-file unchanged status and
content dominated by consecutively numbered display lines. The write
differential compares both refusals and verifies that ordinary pipe-delimited
data is written unchanged. Rust recognizes ASCII display line numbers that fit
in a 64-bit integer, which covers the numbering its reader emits.

Approved overwrites require a current baseline from a complete read or a
successful write in the same CLI process. Read coverage combines pages of the
same file version and excludes redacted or individually truncated lines. The
writer checks file identity, modification time, and SHA-256 against that
baseline before staging and again under a workspace-parent lock immediately
before rename. Concurrent Rust writers use the same lock. External programs
can still change the path between the final check and the rename. On Unix,
replacement preserves ordinary permission bits. Windows replacement uses the
destination's readonly setting. Additional filesystem attributes remain open.

The differential exercises blind and partial refusal, completion through paging,
consecutive writes, and refusal of a redacted read. A Rust test changes the
file bytes while holding size and modification time constant and confirms the
overwrite is blocked before staging. Rust returns its own refusal wording.

Replacement preserves the existing UTF-8 BOM and converts mixed candidate
line endings to CRLF when the first 4096 bytes of the destination contain CRLF.
The reported byte count includes the retained layout. The differential checks
normalization and a candidate that supplies its own BOM. Python can sample
4096 characters for some linted formats, so boundary detection can differ for
files with multibyte text around the sample limit.

The `patch` tool supports a unique literal edit or all literal matches
in an existing workspace file. If no literal match exists, it also supports
the pinned `line_trimmed` fallback: corresponding lines compare after trimming
both ends, while replacement spans cover original lines so indentation,
trailing whitespace, and line layout are retained. Replacement indentation
is re-anchored to the matched file block. Literal matching remains first.
Ambiguous matches fail unless `replace_all` is set; overlapping fallback
spans always fail safely. Ambiguity errors use upstream's text, `Found N matches
for old_string. ... Matches:` followed by up to five `  L<line>: <snippet>` rows
(snippets stripped and cut to 80 characters) and `  ... and N more`. A plain
no-match error appends `Did you mean one of these sections?` with numbered
snippets around the lines most similar to the first line of `old_string`, plus
the visible-whitespace comparison when only indentation differs. A span located
by `block_anchor` or `context_aware` adds upstream's `Non-exact match (strategy:
...)` `note` to the result; for V4A the note is per updated file and uses
`the hunk's`. V4A no-match errors (validation and apply) carry the same hint. It shares write approval, path protections,
structured syntax validation, and atomic replacement. A patch can begin
without a model read, and carries forward overwrite authority only if
the model already knew the complete file. Patch diffs apply workspace
redaction to both sides and are capped at 100,000 bytes.

`tests/compare_patch_file.py` checks ambiguous and successful literal and
line-trimmed matches,
write baselines, invalid JSON, missing files, and output bytes against
pinned `patch_tool`. Rust also verifies diff redaction. The current scope
uses literal matching. Lint results and non-UTF-8 files remain open;
V4A patches are covered in "V4A multi-file patches" below.

## V4A multi-file patches

`patch` accepts a `patch` string instead of `path`/`old_string`/`new_string`, with
upstream's shape selection (`patch_parser.patch_shape`): only non-empty values
count, a call carrying both shapes needs `mode` to break the tie, and a call
carrying neither returns the pinned shape error. The parser
(`patch_parser.py` `parse_v4a_patch`) is ported: whole-line Begin/End markers,
optional markers, CRLF tolerance, `@@ hint @@`, blank lines dropped,
`\` markers skipped, and the same parse-error text. Header paths are
collected with upstream's two header regexes (`file_tools.py` 139-140, 986-1012):
a `..` component is refused with upstream's message, and every path passes the
workspace scope and the write denylists. Binary-document extensions are refused
only for Add and Update, as upstream does. Absolute paths stay refused, as for
single-file `patch`.

Validation (`_validate_operations`) is all-or-nothing and matches upstream:
operations are simulated in order on an overlay, so a Move can feed a later
Update and a Delete can free a later Add. Update hunks use the existing
single-file chain (literal, `line_trimmed`, whitespace, escape, Unicode,
hard-wrap) and the already-applied skip; addition-only hunks check their hint
for uniqueness; Add refuses an existing file and Move refuses an existing
destination; a patch with only context lines is refused. The message prefix
`Patch validation failed (no files were modified):` and bullet format match.

Apply (`apply_v4a_operations`) runs the operations in order. Update retries a
failed hunk inside the pinned 500/2000-character window around its hint, then
skips an already-applied hunk, as `_apply_update` does. Add writes the `+` lines
joined by a line feed with no trailing newline. Output matches upstream: diffs are
joined, `files_created` and `files_deleted` list resolved paths, `files_modified`
lists every header path (both Move ends), `resolved_path` appears for exactly one
path, a Delete diff is a unified diff to `/dev/null` (or `# Deleted:`), a Move
reports `# Moved: a -> b`, and `_hint` follows `Could not find` errors. Diffs now
emit lines verbatim like `difflib` (no "No newline" marker), which also applies to
single-file patches.

Every write, delete, and move goes through the workspace capability layer. Update
and Delete require the file to still match the snapshot just read; Add uses
create-new publication so an existing file is never overwritten; Move claims the
destination with an atomic hard link and then removes the source, so it never
replaces an entry. Approval remains one checkpoint per call.

`tests/compare_patch_v4a.py` compares 29 cases (output and final file trees)
against pinned `patch_tool`, including CRLF patch text and files, overlays,
parse errors, windowed hints, and missing or occupied paths.

Deliberate or open differences:

- Upstream applies JSON/YAML/TOML syntax gates at write time, so an earlier file
  may already be changed when a later one is refused. Native checks syntax on the
  simulated result during validation and refuses the whole patch.
- Stale-edit `_warning`: `patch` (targeted and V4A, one warning per header path joined
  with ` | `) reports upstream's `file_state.check_stale` text when the file's mtime
  differs from the one seen at the last read or successful write ("was modified since
  you last read it on disk ..."), or when the last read was paginated ("partial view").
  A never-read file gets no warning, as upstream. The warning rides on failures too.
  Not ported: the sibling-subagent writer messages, the `_path_resolution_warning`
  workspace-divergence check, and the legacy `Warning: ... may be stale` text (it only
  fires when `file_state` is silent, which the single-task native state never is).
- Lint: the result carries `lint`, a map from each written header path (Add, and Update
  that changed the file) to upstream's `LintResult.to_dict()`: `{"status": "ok",
  "output": ""}` for `.json`, `.yaml`, `.yml`, `.toml` (already parsed fail-closed before
  the write). `.js`, `.ts`, `.go`, `.rs` run upstream's commands (`node --check`, `npx tsc
  --noEmit`, `go vet`, `rustfmt --check`, 30 s timeout, stderr merged, exit 124 on timeout)
  on the written file when the tool is on `PATH`; `.py` runs `ast.parse` through
  `python3`/`python`. Upstream's skipped texts apply only when the tool is absent (`{tool}
  not available`, `No linter available for .py (missing dependency)`, `No linter for {ext}
  files`), when a tool says it cannot run (`{tool} not usable: ...`), or when a project
  `tsconfig.json` is an ancestor of a `.ts` file. A failed Python lint with known pre-write
  text reports only new lines (`New lint errors introduced by this edit ...`) or the
  `Pre-existing lint errors` message. Delete and Move add no entry.
- `write_file` and the single-file `patch` results carry `lint` (one dict, as upstream's
  `WriteResult.lint` / `PatchResult.lint`). Upstream lints the path exactly as given
  (raw); the Rust linters receive the resolved absolute path, which is the file's real
  location. V4A keys its map by the shown header path, as upstream's `op.file_path`.
- Delete of a file above the read limit (16 MiB native, 50 MiB upstream) is legal, as
  upstream: validation accepts it and apply removes it without reading, reporting
  `# Deleted: path`. Move of such a file is still refused.
- Open: `lsp_diagnostics` and the LSP-dependent lint tiers (LSP-redundancy skip,
  untrusted-workspace skip, Hermes-managed Node); Python is checked by an external
  interpreter rather than in process, so a host without Python reports the skip text.
  Upstream's shell-linter delta re-lints the file on disk, so a failing `.js`/`.go`/`.rs`
  check reports `Pre-existing ...` only when pre-write content was captured, which
  upstream does for in-process extensions alone (so effectively never for them).
- Deleting a file above the read limit is refused; upstream allows it without a diff.
- A Move into a missing directory fails in the apply phase with native error text
  (upstream's `mv` text differs).
- A Move header with an empty destination lets upstream's whole-text header
  regex span into the next line; native reports the parse error instead.

## Toolset scope refusals

A tool outside the active selection produces a durable, paired no-effect
result. The runtime skips approval and execution for a scope refusal and
continues with the next call in the batch. The refusal matches
`tools/deferral.py::unavailable_in_session_reason` in the pinned Python
checkout. The Todo differential compares the exact error and checks the
stored call ID and effect disposition. Provider and SQLite integration tests
cover mixed batches with blocked and permitted calls. Per-path and backend
scope, tool search, and hosted policy remain open.

## Workspace text reads

Repeated reads of the same workspace path and requested page use a bounded
process-local cache. A byte-version match returns the pinned unchanged payload
once, followed by the repeated-read refusal. An intervening non-file tool
resets the refusal counter. A changed file is read normally. The differential
compares all three results with one pinned Python task. Compaction hooks and
deduplication across equivalent page arguments remain open.

The reader reports balanced conflict markers in the visible page and advises
using a narrower range when a broad read truncates a file over 512,000 bytes.
A conflict warning takes priority when both apply. Differential cases compare
complete and partial conflict blocks and broad and narrow large-file reads.

`chat --toolset file --workspace PATH` exposes a native `read_file` tool for
UTF-8 regular files up to 16 MiB and directory listings. The host opens a directory capability for the
selected workspace and resolves relative components under that handle without
following links. The workspace must be separate from the Rust state tree.
The tool rejects path escapes, hard links, special files, and the protected
project environment filenames from the pinned read guard. It returns bounded
line-numbered pages, supports tail offsets, and emits continuation hints. A
directory path returns directories first, followed by other entries ordered by
name. It retains at most 500 rows and observes the output character budget.
The formatter escapes names that would put an entry on multiple lines.

```sh
cargo build --locked -p hermes-cli
/path/to/hermes-upstream/.venv/bin/python tests/compare_read_file.py \
  --upstream /path/to/hermes-upstream --rust-binary target/debug/hermes
```

This compares eleven complete results with `tools/file_tools.py::read_file_tool`,
covering BOM and CRLF, tail offsets, paging, empty and past-EOF reads, line
clamping, the output character budget, root and nested directories, and the
500-entry listing cap. The CLI integration test also checks
scope failures for traversal, hard links, protected files, state directory
overlap, and directory symlinks on Unix. Symlink rows show target text without
following it. Programmatic directory output, extraction, full content redaction,
missing-file suggestions, read deduplication, large files, and remote backends
remain open.

## Workspace filename search

The file toolset exposes `search_files` with `target: files`. It discovers
regular files and directories by basename glob through the same workspace
capability as `read_file`. The traversal skips protected names and symlinks,
reports a lower bound when another match exists beyond the requested page, and
stops after the current filesystem operation when the turn is cancelled.
The page limit is 1,000 results.

`tests/compare_read_file.py` compares six additional cases with
`tools/file_tools.py::search_tool` at the pinned revision. Those cases cover
nested matches, a matched directory, no matches, explicit file roots taking
precedence over the glob, and an offset beyond the file's only result. The comparison normalizes absolute paths to workspace
relative paths and ignores discovery ordering within a complete page. Rust
tests cover continuation pages, cancellation, and excluded subtrees.

Ripgrep ignore rules, exact modification-time ordering, multi-root arguments,
permission diagnostics, and repeated-search tracking remain open.

## Workspace regex search summaries

`search_files` supports `target: content` with `output_mode: files_only` or
`output_mode: count`. It searches regular UTF-8 workspace files with single-line
regexes and an optional filename glob. Results contain only paths and counts.
Count mode counts matching lines once per line and paginates by matching file.
The reader uses the same size, link, and workspace checks as `read_file`.

Five direct comparisons in `tests/compare_read_file.py` cover case-insensitive
patterns, per-file line counts, glob filters, missing matches, and an offset past
an explicit file. The comparison normalizes workspace paths and discovery order
and excludes upstream's completeness note for ignore rules. Rust tests cover
filtering and count-only results. Multiline patterns, full ignore
rules, and upstream zero-match guidance remain open.

Content mode returns matching lines with file paths and line numbers. It
paginates by matching line, applies the workspace redaction passes, and
clamps each snippet to 500 characters. Pages with five or more rows use the
pinned path-grouped format unless an embedded newline makes a path ambiguous.
Two direct comparisons cover a paged result with a masked credential and a
complete grouped result. The comparison normalizes workspace paths and omits
the upstream ignore verification note.

Content mode accepts `context` up to 1,000 lines before and after a match.
It merges overlapping windows within each file and applies the same workspace
redaction to matching and context rows. Pagination counts each emitted source
line once. Two additional pinned Python cases cover overlapping windows and a
page boundary inside the window.

## Raw HTTP header redaction

`read_file` masks literal credentials on raw Authorization, Proxy-Authorization,
API-key, Cookie, and Set-Cookie lines. It preserves header names, supported
variable references, the authorization scheme, and cookie prose without a
name-value pair. Redaction runs before line and page clamping so a clipped
token is never passed to the matcher as if it were complete.

The HTTP header fixture in `tests/compare_read_file.py` compares the complete
page with the pinned `read_file_tool` result. Rust tests cover case folding,
references, CRLF, cookie prose and raw API-key values. The pinned
`tests/agent/test_redact_headers.py` and `tests/agent/test_redact_header_references.py`
document the broader surface. Inline shell and JSON contexts, advanced
references, key blocks, and redaction across other outputs remain open.

## Contiguous provider keys

`read_file` replaces recognized contiguous provider keys with the pinned
non-reusable marker format. It preserves the provider label and omits the
credential body. Supported shapes include the OpenAI-style, GitHub, Slack,
Google, AWS, and GitLab families in the ported prefix table. For a token joined
to an identifier by a separator, the masker uses the pinned mixed-character
test to preserve ordinary project and configuration names.

The provider fixture in `tests/compare_read_file.py` compares the complete
page with pinned `read_file_tool`, including a prefixed token in a bearer
header. Rust tests cover distinct contiguous matches and benign names.
Overlapping matches, keys split by control characters or line breaks,
the SendGrid pattern, runtime-registered patterns, and non-prefix credential
shapes remain open.

## Private-key blocks

Workspace file reads track PEM and PGP private-key delimiters before selecting
the requested page. A block appears as one redaction marker when the page
intersects it, while line numbers and continuation offsets still refer to the
source file. Content searches exclude lines in a recognized private-key block
from matches and counts. This closes the partial-page and search gaps observed
in the pinned implementation, which does its private-key masking after
extracting output.

`tests/compare_read_file.py` compares a complete PEM block with pinned Python.
Rust tests cover partial pages, an unterminated block, and both matching-line
and count searches over a PGP block. Inline text on delimiter lines is
redacted with the rest of the line. PuTTY, age, and base64-encoded PEM formats
remain open.

## Chat model-call budget

The selected profile's `agent.max_turns` controls the number of model requests
in one Rust chat turn. Legacy root `max_turns` is used only when the nested key
is absent; an explicit `--max-turns` flag wins. Positive integers, floats
truncated toward zero, numeric strings, and the pinned unlimited spellings are
accepted. Invalid values, booleans, null, and nonpositive values resolve to
unlimited, matching `config.py::resolve_turn_limit`. When the setting is
absent, Rust retains its existing default of 32 model calls; pinned Python
defaults to unlimited. Rust currently resolves profile config for this CLI
entry point and does not bridge `HERMES_MAX_ITERATIONS`. The runtime counts
model requests; Python's broader agent loop uses the same configured cap
through its iteration accounting, which can include control-flow iterations
that do not map one-to-one to provider calls. On exhaustion Rust stops before
the next model request and leaves already persisted user input, assistant tool
intent, and tool results in session history.

## Native gateway HTTP

`hermes gateway` serves unauthenticated `GET /health` and `/v1/health`, plus
Bearer-authenticated `GET /v1/models` and `POST /v1/chat/completions`.
It requires a non-placeholder
`API_SERVER_KEY` of at least 16 characters before binding, defaults to
`127.0.0.1:8642`, and reads `API_SERVER_HOST`, `API_SERVER_PORT`,
`API_SERVER_MODEL_NAME`, and the selected profile. The advertised model follows
the pinned precedence: `API_SERVER_MODEL_NAME`, selected named profile, then
`hermes-agent`. Ctrl+C requests Axum graceful shutdown.

The chat route accepts the multi-message shape described below, authenticates
before reading model settings or opening a session, and stores the turn in
the selected profile's SQLite database. The selected profile supplies the
provider URL, mode, and model. The request's optional model label is reflected
in the response envelope. The loopback test verifies that request fields
cannot change the provider URL or enable tools and that streaming requests
receive 400. The pinned Python handler comparison checks the authenticated
response envelope and normalizes generated IDs and timestamps.

Authenticated callers can continue a stored conversation within the selected
profile through `X-Hermes-Session-Id`. The gateway validates the header,
acquires the SQLite session lease, replays stored history, and echoes the
session ID in the response. Unknown IDs return 404 before the provider call.
The loopback test checks history replay and that invalid and unknown IDs
produce no model request. The comparison checks response headers and a
second turn against the pinned Python handler.

```sh
/path/to/hermes-upstream/.venv/bin/python tests/compare_gateway_chat.py \
  --upstream /path/to/hermes-upstream --rust-binary /path/to/hermes
```

Implicit session ID derivation, tool execution, `/v1/responses`, runs and sessions, profile multiplexing, and
managed service lifecycle remain open.

The Anthropic differential can launch through these settings with
`--from-profile` and compares the resulting request to the pinned adapter.
Implicit provider discovery, provider-defined endpoint defaults, managed
configuration, environment interpolation, and model inference remain open.

## Gateway multi-message chat requests

`POST /v1/chat/completions` parses `messages` like the pinned
`_parse_chat_messages` and `_handle_chat_completions`. All `system` messages
join with a newline into the request's ephemeral system prompt. Rust layers it
after the selected profile SOUL.md with a blank line and strips the result, as
the pinned agent does. `developer`, `tool` and unknown roles are ignored; roles
are case sensitive. The last `user` or `assistant` message is the current turn,
even when it is an assistant message, and the rest of that sequence is client
history. Content is normalized like `_normalize_multimodal_content`: text,
`input_text` and `output_text` parts join with a newline, `null` becomes the
empty string, and scalar or object content is stringified with Python `str`.
Text is capped at 65,536 characters and part lists at 1,000 items.

Validation errors return 400 with the pinned bodies: bare `{message, type}` for
missing, non-list or empty `messages` and for no visible final user message;
and the OpenAI envelope with `param` `messages[i].content` and codes
`unsupported_content_type`, `invalid_image_url` or `invalid_content_part` for
file parts, unknown part types, bad image URLs and bad image detail. Malformed
JSON returns `Invalid JSON in request body` with null `param` and `code`. The
body is validated before the session header, as upstream does, and the body
limit is 10 MB. `stream` uses the pinned `_coerce_request_bool` rules.

With `X-Hermes-Session-Id` the stored session supplies history and the body's
history is discarded, as upstream replaces it from the store. Without the
header the gateway derives an implicit session ID (see "Gateway implicit
session IDs") and sends the client history to the model for that turn. Only the current user message and the assistant reply are
stored: the pinned agent flush stamps `conversation_history` rows as already
durable and never writes them. `_build_response_conversation_history` governs
the Responses store, which is a separate route and is not ported here.

`tests/compare_gateway_chat.py` runs 26 request shapes through the pinned
handler with agent execution replaced, and compares status, error body and the
agent's user message, history and ephemeral prompt with the Rust provider
request. `crates/cli/tests/gateway_messages.rs` covers provider requests,
stored rows and the error table.

Open gaps: image parts pass upstream validation but Rust returns 400
`unsupported_content_type` because the model adapters send text only. A non
object body or message entry returns 400 here while the pinned handler fails
with an unhandled 500. Python `str` of an object or float uses sorted keys and
Rust number formatting, so nested objects with unsorted keys and exponent
floats can differ. Oversized bodies are not compared against the pinned 413
shape. Tool role messages in the request body, per-request model routing and the
`hermes_notification_category` field remain open.

## Gateway tool calls

A gateway chat turn runs the model's tool calls server side through the same
`run_turn` loop and `Tools` dispatcher as CLI turns. `_create_agent` in
`gateway/platforms/api_server.py` enables `_get_platform_tools(config,
"api_server")`, whose default is `hermes-api-server`. Rust implements the
`todo` and `file` toolsets of that bundle: the file tools (`read_file`,
`search_files`, `write_file`, `patch`) use the gateway process's working
directory as their workspace, as upstream's file tools do. An explicit
`platform_toolsets.api_server` list in the profile selects `todo`, `file` or a
composite (`hermes-api-server`, `hermes`, `hermes-cli`); an empty list sends no
tools. A working directory that overlaps the profile state cannot be a
workspace, so only `todo` stays available. The `web` toolset is offered for an
explicit `web` entry, and in the default bundle only when `FIRECRAWL_API_KEY` or
`FIRECRAWL_API_URL` is set (upstream's `check_fn`). Other bundle tools (browser,
skills and the rest) are not ported.

The turn budget is `agent.max_turns` from the profile (legacy root key as for
the CLI) and is unlimited when absent, as `_current_max_iterations` is
upstream; the CLI's default of 32 does not apply to the gateway. A turn is
bounded by 600 seconds. Budget exhaustion and tool-loop errors return the
existing 502 `model_error` (buffered) or an `error` finish chunk (SSE). Pinned
Python returns 502 `agent_incomplete` or a 200 with `finish_reason` `length`
and `hermes` extras; that shape remains open.

Persistence uses the CLI boundaries: the user row, the assistant tool intent
before execution, each tool result as it completes and the final assistant
reply. Buffered responses return only the final text. Streams carry text
deltas from every model round plus `event: hermes.tool.progress` frames
(`tool`, `emoji`, `label`, `toolCallId`, `status` running then completed),
matching `_on_tool_start` and `_on_tool_complete`; underscore tools and
completions without a start are dropped. Labels follow `build_tool_preview`
for the five implemented tools. `tests/compare_gateway_chat.py` drives the
pinned handler's callbacks for seven calls and compares the Rust stream.

Approvals follow upstream's gate (`approval/gate.py::_run_approval_gate`,
`_presence`). `HERMES_YOLO_MODE` or `approvals.mode: off` approve first. On a
streamed `POST /v1/chat/completions`, upstream registers the completion ID as a
run (`_register_stream_approval`) and a tool call that needs approval emits
`event: approval.request` with the flagged action (`command`, `description`,
`pattern_key(s)`, `allow_session`, `allow_permanent`), `request_id`, `timeout_s`,
the run envelope (`event`, `run_id` = the `chatcmpl-` completion ID, `timestamp`,
`session_id`) and `choices` (`once`, `session`, `always`, `deny`; fewer when the
scope is narrower, `_approval_event_choices`). The client answers with
`POST /v1/runs/{run_id}/approval` and a bearer key (`_handle_run_approval`).
Body: `choice` (`once`, `session`, `always`, `deny`; `approve`, `approved` and
`allow` mean `once`; case and surrounding space ignored) and an optional
`request_id`. Success is `{"object": "hermes.run.approval_response", "run_id",
"choice", "request_id"?, "resolved": 1}`. Errors use the OpenAI envelope
(`message`, `type`, `param`, `code`): 401 on a bad key, 404 `run_not_found` for
a run the key's scope does not own, 400 `Invalid JSON`, 400
`invalid_approval_request` (blank, non-string or over 256 characters),
400 `invalid_approval_choice`, 409 `approval_not_active` once the stream ended
and 409 `approval_not_pending` when nothing (or a different `request_id`) is
pending. A `once` answer runs the call, `session` caches the tool and rule for
the rest of that completion only (upstream keys it by completion ID, never the
shared session), `always` also stores a permanent profile grant (listed by
`hermes approvals list`), `deny` and silence refuse. The wait lasts
`approvals.timeout` (default 300 seconds) and expiry refuses the call; the
prompt is withdrawn if the client disconnects. Answers are bound to the run
and its auth scope (profile and API key digest), and to the pending
`request_id` when given.

A buffered request, or a stream that cannot be answered, registers no notifier;
upstream then treats `api_server` as an unattended platform and resolves from
`approvals.unattended_mode` (`approve` or the default `deny`) instead of
prompting. Rust follows this and no longer reads `single_query_mode` on the
gateway, which belongs to `chat -q`. A refused call tells the model the "no
approval channel is available" error and the turn continues. Upstream does not
gate ordinary file writes, so Rust is stricter: its prompt covers workspace
`write_file` and `patch`, with the rule `path:<path>` (or a digest of a V4A
patch) as the session and permanent grant identity. The prompt shows only the
path, never file content. Rust words its own refusals and 401 body.

### `/v1/runs` lifecycle

`POST /v1/runs`, `GET /v1/runs/{id}`, `GET /v1/runs/{id}/events` and
`POST /v1/runs/{id}/stop` follow `gateway/platforms/api_server_runs.py`
(`_handle_runs`, `_handle_get_run`, `_handle_run_events`, `_handle_stop_run`)
with the same bearer auth and a run owned by the key and profile scope that
started it (404 `run_not_found` otherwise). Create answers 202
`{"run_id": "run_<hex>", "status": "started", "replayed": false}` and runs the
turn in the background. It validates the `X-Hermes-Session-Key` header, JSON
body (400 `Invalid JSON`), `Idempotency-Key` (1-255 visible ASCII, 400
`invalid_idempotency_key`), `input` (string or message list; 400 `Missing
'input' field` / `No user message found in input`), `author` (400
`invalid_author`), `conversation_history` and `instructions`. A repeated key
with the same body replays the run (202, `replayed: true`,
`Idempotency-Replayed: true`); a different body is 409
`idempotency_key_conflict`. Session is the body `session_id` (resumed if
stored, created if not) or the run ID.

Status is a `hermes.run` record (`run_id`, `status`, `created_at`,
`updated_at`, `session_id`, `model`, `last_event`, then `output`, `usage`,
`completed`, `partial`, `interrupted` or `error` once settled). Statuses are
`queued`, `running`, `waiting_for_approval` (with the `approval` event),
`stopping`, `completed`, `failed` and `cancelled`. Events are SSE frames
`id: <seq>` plus a JSON `data:` carrying `event`, `run_id`, `timestamp` and
`seq`: `message.delta`, `tool.started`, `tool.completed`, `approval.request`,
`approval.responded`, and `run.completed`, `run.failed` or `run.cancelled`,
bracketed by `: open` and `: stream closed` comments. Resume with
`Last-Event-ID` or `?last_seq=`; a cursor older than the 1000-event backlog
gets `replay.truncated`. Stop returns `{"run_id", "status": "stopping"}` and
cancels the turn (including a pending approval), or the settled record.

`POST /v1/runs/{id}/steer` follows `_handle_steer_run`: 404 `run_not_found`,
then 409 `run_not_accepting_steer` unless the status is `running` (queued,
`waiting_for_approval`, `stopping` and settled runs refuse before the body is
read), then 400 for an invalid body (`Invalid JSON in request body`, `Request
body must be a JSON object`) or 400 `invalid_steer_input` when the first
truthy of `input`, `message`, `text` flattens (text parts, as chat content) to
nothing. It answers `{"object": "hermes.run.steer", "run_id", "accepted":
true}`, sets `last_event` to `run.steered` and publishes `run.steered` with
`accepted: true`. The runtime (`hermes_runtime::SteerQueue`,
`run_turn_steered`) drains the queue after each completed tool batch and
stores the text as its own user message after the tool results, wrapped in
upstream's `[OUT-OF-BAND USER MESSAGE ...]` marker (`steer_user_row`), so a
cancel before the drain loses nothing durable. Steers queued after the last
batch ride as `pending_steer` (newline-joined) on the terminal event and status.
The runtime also drains before each model call (upstream `turn_iteration_prep`
pre-API-call drain, after compaction): only when the transcript tail is a tool
result, the row goes right after it; otherwise (no tool result yet, e.g. a
no-tool turn) the text stays queued and is handed back as `pending_steer`, as
upstream requeues. The drained text is restored if the durable write fails or
the turn is cancelled mid-write. Upstream exposes steer only on `/v1/runs` (not
chat completions or Responses), so there is no further surface to port.
`/clarify` and `/resolve-unknown` need upstream's session authority
(`respond_run`, `resolve_unknown_run` answer `not_found` without one), so an
owned run gets 409 `{"error": {"message": "not_found", "code": "not_found"}}`
(clarify validates a JSON object body first; resolve-unknown ignores the body);
there is no Rust clarify tool to answer.

Durable store (`api_server_run_idempotency.py`, `_durable_run_status`):
a run admitted with an `Idempotency-Key` is reserved in `run_idempotency` in
the profile's `sessions.sqlite3` (unique `(scope, key)` inside `BEGIN
IMMEDIATE`; fingerprint, run ID, public status JSON, owner pid and start-time
fingerprint). Status writes happen on a status change, a terminal status, or
a change to `output`, `error`, `usage`, `pending_steer` or `session_id`, as
`_set_run_status`, on one writer thread. A lookup precedes the concurrency
check and a replay resolves even at the cap; a replay answers 202 with the
run's current status (loaded from the store when this process does not hold
it). Terminal rows older than 24 hours (`RETENTION_SECONDS`) are pruned at
the next lookup or reserve; unfinished rows never are. After a restart,
status, stop, steer and replay load the record; a non-terminal run whose
owner pid is gone, or has a different start time, becomes `interrupted` with
`error` "The gateway restarted before this run settled." and `last_event`
`run.interrupted`, persisted. Graceful shutdown (SIGINT) marks unfinished
runs `interrupted` with "Gateway shutdown interrupted the run." (event
`run.interrupted`) and flushes before exit. The event backlog stays in memory
and bounded at 1000 as upstream, so a restored run's `/events` is 404, as
upstream. Rust differs in: the owner start time is `ps -o lstart=` text, not an
integer; runs without a key are not persisted (as upstream); an unreadable
store fails startup rather than falling back to process memory (503
`store_unavailable` if it fails mid-run); the one-hour in-memory key TTL is
gone; room-grant `retention_until` and `acknowledged_at` are not ported.

Admission is capped by `gateway.api_server.max_concurrent_runs` (default 10,
`0` disables, negatives read as `0`, unreadable config keeps the default). A
new run past the cap is 429 with `Retry-After: 1` and `{"error": {"message":
"Too many concurrent runs (max N)", "type": "rate_limit_error", "param": null,
"code": "rate_limit_exceeded"}}`; an idempotent replay or conflict resolves
first, as upstream. `queued`, `running`, `waiting_for_approval` and `stopping`
runs hold a slot. `tool.completed` carries `error` from the JSON shape of the
result (`user_summary`, terminal `exit_code`, `error`/`message` with
`success: false`) and a `preview` of the result, secret-redacted line by line
before it is cut to 500 characters with a trailing `...`. A prepare failure
reports its redacted error chain; a model failure keeps the generic `The
configured model request failed`; a spent model-call budget or an empty
response fails with `turn_exit_reason` (`max_iterations_reached(N/N)`,
`empty_response_exhausted`) and no `error`, as upstream's non-finished results.
A completed run carries `runtime` (`provider`, `model`, `route_source`, and
`requested` when the body named a model).

Open gaps: runs are in memory for this process only (no durable idempotency
store, no `interrupted` restart recovery); the cap counts runs only, not chat
and responses turns that upstream counts as agent work; session-authority
`/clarify` and `/resolve-unknown`, `resolve_all`, room grants, `previous_response_id` chains,
model routing and request model overrides (a body `model` is echoed, not used),
the runtime `provider` (always empty) and `model_routes` sources,
`turn_exit_reason` values other than the two above, `message.interim`,
`reasoning.available` and subagent events, the `tool.completed` failure
detection for non-JSON failure markers and the redactor's non-line patterns,
multimodal `input` parts, and the Responses and session-chat approval
surfaces. `conversation_history` roles other than `user` and `assistant` are
dropped. Serialized JSON keys are alphabetical, not upstream's insertion order.

`crates/cli/tests/gateway_tools.rs` covers a tool call followed by text in
Chat Completions, Anthropic Messages and Responses (buffered), a streamed
Chat Completions turn, approval settings, streamed prompts answered once,
for the session, always, denied and timed out, answer authentication, validation
and request binding, the budget and toolset selection.
`crates/cli/tests/gateway_runs.rs` covers run create, status, event replay and
resume, approval park and resume, stop, steer delivery and refusals,
clarify and resolve-unknown refusals, idempotency, validation, the
concurrency cap, tool result previews and error flags, runtime, and exit reasons.
`tests/compare_gateway_chat.py` also stages a pending approval in the pinned
`_handle_run_approval` and compares status and body of twelve answers
(unknown run, bad JSON, bad choice, bad or other request ID, alias, ended run)
with Rust's.

Open gaps: progress events for
blocked or unknown tools (upstream emits running then completed for a call
the approval layer refuses); previews for tools beyond the five implemented
and the `display` settings; `platform_toolsets` composite and default-off
resolution beyond the names above; MCP and plugin toolsets; the
`tool_progress_events: false` opt-out; terminal working directory
configuration.

## Gateway implicit session IDs

Without `X-Hermes-Session-Id`, `_handle_chat_completions` calls
`_derive_chat_session_id` (`gateway/platforms/api_server.py`): the ID is
`api-` plus the first 16 hex digits of SHA-256 over the UTF-8 text
`<system prompt or empty>\n<first user message>`. The system prompt is the
newline-joined `system` messages and the first user message is the first
`user` entry of the conversation (empty when only assistant messages exist),
both after content normalization. The profile persona is not part of the seed.
The `/p/<profile>/` namespace prefix does not exist in Rust. The ID is returned
in `X-Hermes-Session-Id` for buffered and streamed responses.

An existing derived session is resumed and a missing one is created. The
history sent to the model is the client's body history only, as upstream passes
`conversation_history` from the body and loads the store only for an explicit
header; rows already stored are not shown to the model. The turn appends its
user and assistant rows to the session. A failed turn keeps its user row, and
the retry with the same opening appends the user row again before the reply:
the pinned chat route does not call `adopt_unanswered_turn`, which only the
`/v1/runs` retry lane uses. An explicit header wins over the fingerprint and
still needs a stored session (404 otherwise).

`tests/compare_gateway_chat.py` checks derived IDs for eight system/first-user
pairs (including newlines and non-ASCII text) and for every header-less
multi-message case against the pinned Python. Native tests are in
`crates/cli/tests/gateway_implicit.rs`.

Open gaps: the session authority generation lookup (`_implicit_chat_session`
for deleted sessions) and `/p/<profile>/` seed namespacing. `chatcmpl-` completion IDs still embed
the session ID rather than a random token.

## Gateway idempotency keys and session keys

`_handle_chat_completions` runs a buffered turn through `_run_idempotent`
(`gateway/platforms/api_server_openai_routes.py`) and the module-level
`_IdempotencyCache` (`gateway/platforms/api_server.py`, `_idem_cache`). Rust
keeps the same semantics in `crates/gateway/src/api_server/idempotency.rs`:

- The cache lives in memory in the gateway process (nothing is persisted) and
  holds at most 1000 entries for 300 seconds. Expired entries go first, then the
  entry whose key was first inserted; overwriting a key keeps its position.
- The cache key is `sha256(profile or "default", API key)`, the route
  `chat_completions` and the raw `Idempotency-Key` value (first header, not
  stripped; an empty value means no key), so keys never replay across API keys
  or profiles.
- The fingerprint hashes `model`, `provider`, `model_options`, `messages`,
  `tools`, `tool_choice`, `stream` and `hermes_notification_category`; other
  fields and headers (including both session headers) are ignored.
- A matching fingerprint replays the stored turn with a 200 and a fresh
  response `created`; a different body under the same key is not a conflict,
  it runs and replaces the entry. Concurrent duplicates with the same key and
  fingerprint share one run that a disconnecting client does not cancel.
  Failed runs are not cached. Streamed requests return before the cache and
  neither read nor write it.
- `X-Hermes-Session-Key` is stripped, empty means absent, more than 256
  characters is 400 `Session key too long`, and it is checked before
  `X-Hermes-Session-Id`. It is echoed in `X-Hermes-Session-Key` on buffered
  (including replayed) and streamed 200 responses. It does not change the
  session ID, implicit or explicit.

`tests/compare_gateway_chat.py` runs the pinned adapter with the real
`_run_idempotent` and compares statuses, error bodies, model call counts,
session headers and replayed text for replay, other bodies, absent and empty
keys, concurrent duplicates and the session key cases. Native tests are
`crates/cli/tests/gateway_idempotency.rs` and the cache unit tests.

Open gaps: upstream scopes long-term memory and per-request routing by the
session key, which Rust does not have, so it is only validated and echoed. The
upstream 403 for a missing API key cannot occur because the Rust gateway
requires one. Upstream also echoes the key on its 502 incomplete-run body.
Rust model failures stay 502 `model_error` and do not echo it, where upstream
turns an exception into a 500. The fingerprint hashes
canonical JSON, so reordered keys inside `messages` replay in Rust but are a new
run upstream, which hashes `repr` of the Python dict. The durable
`/v1/runs` and `/v1/responses` idempotency records, and the session authority
bypass, are not ported. `/p/<profile>/` mirrors and room grant scopes do not
exist in Rust.

## Provider token usage

Completed buffered Chat Completions, Anthropic Messages, and OpenAI Responses
calls emit a JSON `usage` runtime event with uncached `input_tokens` and
`output_tokens`. Usage events also include `cache_read_tokens` and
`cache_write_tokens` from the provider's usage fields. Chat Completions and
Responses subtract those counts from the supplied input count. Anthropic
supplies the uncached input count directly. These events leave plain CLI
output and stored transcripts unchanged.

Successful streams also emit normalized usage when their providers supply it.
Chat Completions can report usage in a frame with no choices. Anthropic
merges the message-start counters with the top-level `message_delta.usage`
counters and waits for `message_stop`. Responses reads usage from the
successful terminal response. Failed streams emit no usage event.

The adapters compare counter normalization with the pinned Python
`agent.usage_pricing.normalize_usage`, including integer strings, fractional
counters, missing or invalid counters, and cached input. Rust caps counters
at `u64::MAX`. The script exercises buffered and streamed replies.

### Durable usage accounting and pricing

After each completed model call the runtime adds the call's counters to the
session row in the profile's `sessions.sqlite3` (`session_metadata`, the table
that also holds imported lineage): input, output, cache-read, cache-write and
reasoning tokens, `estimated_cost_usd`, `api_call_count`, and the route columns
`model`, `billing_provider`, `billing_base_url`, `billing_mode`, `cost_status`,
`cost_source` and `pricing_version`. The statement follows upstream's
incremental `update_token_counts`: counters and estimated cost add to the stored
totals (NULL counts as zero, so imported sessions keep counting), status, source
and version overwrite when given, route columns fill only while empty, and the
first accounted call of a session with no recorded API calls replaces the
requested route. Resuming a session keeps adding to the same row. A call that
reports no usage records nothing, and a failed accounting write never fails the
turn (upstream queues and swallows these too). Usage events add
`reasoning_tokens` (read from `output_tokens_details`, `completion_tokens_details`
or `thinking_tokens`; part of output, never priced twice) and
`cache_write_1h_tokens` (Anthropic `cache_creation.ephemeral_1h_input_tokens`)
only when non-zero.

`session_model_usage` ports upstream's table (primary key session, model,
provider, base URL, billing mode, task) and `_record_model_usage`: every
incremental update also adds its delta to the row of the route active for that
call, so a mid-session model switch is split correctly while the session row
keeps its first route. A missing route falls back to the session row for main
rows (`task` empty); auxiliary rows never inherit it and stay `unknown`/empty.
Pinned upstream sends the gateway through the same per-call incremental
`update_token_counts` as the CLI (no pinned main-loop caller passes
`absolute=True`; only the worker `usage.main` payload can), so the native gateway
now forwards `record_usage` through its client-history wrapper and persists the
same row; `SqliteSession::set_usage_absolute` ports the absolute variant (sets
counters, cost and call count, skips the breakdown) for callers that need it.
Compaction summary calls report their provider usage and are recorded with
`record_auxiliary_usage` under task `compression` (breakdown only, session
counters untouched, as upstream's aux accounting). A summary that fails (for
example truncated) records nothing, unlike upstream, which records at response
validation. Covered by `crates/sqlite/tests/usage_accounting.rs`, a runtime
compaction test, and `crates/cli/tests/gateway_usage.rs`.

Pricing ports `estimate_usage_cost` over a bundled subset of the official-docs
snapshot: Anthropic, OpenAI (GPT-5.6 and the older table), DeepSeek and Google
Gemini rows with exact integer-thousandth arithmetic, Anthropic dotted and
`anthropic/` model normalization, whole-request context tiers for Gemini Pro,
1-hour cache writes at 2x input, a missing rate with tokens as `unknown`, and
`openai-codex` as `included`. The Rust CLI has no provider setting, so the
provider is inferred from the endpoint host (or an `anthropic/`, `openai/`,
`google/` model prefix); a look-alike host prices as `unknown`. Unit tests cover
rates, tiers, normalization and host inference, and
`crates/sqlite/tests/usage_accounting.rs` covers accumulation across tool-loop
calls, turns and resume, unpriced routes, and imported rows. Open: GPT-6
tiers and Ultrafast/priority/fast service tiers, Bedrock, Fireworks and
MiniMax rows, OpenRouter/Nous/models.dev/endpoint catalogs, the 30m/12h
OpenAI cache write tiers, actual cost, auxiliary usage for tasks other than
compaction, the v20 seed of `session_model_usage` from older session aggregates,
and any CLI display of cost; there is no
differential script against `update_token_counts` yet.

```sh
/path/to/hermes-upstream/.venv/bin/python tests/provider_usage_differential.py \
  /path/to/hermes --upstream /path/to/hermes-upstream
```

## Gateway chat SSE

Authenticated text chat streams through configured Chat Completions, Anthropic
Messages, and generic Responses providers.
The gateway emits the assistant role, text deltas, terminal chunk, and
`[DONE]`, preserving the session header. The bounded event channel applies
backpressure. A disconnect cancels the turn and bounds task cleanup. Loopback
tests cover failure and same-session recovery. The pinned gateway comparison
checks frame ordering, chunk shape, and session continuation. Buffered responses and successful SSE terminal chunks report provider usage.
Prompt totals include cached input. The pinned gateway comparison checks nonzero
usage in both envelopes and compares all three native provider modes.
Structured status events remain open.

## Fresh gateway request history

A gateway chat request without `X-Hermes-Session-Id` opens a new session and
saves the user message before the provider call, as pinned Python does. A
success appends the assistant reply, giving [user, assistant] with the plain
text `APIServerAdapter._build_response_conversation_history` stores for an
empty prior history. A provider error or a truncated or invalid stream
(Chat Completions, Anthropic Messages, Responses) keeps the user message and
stores no partial reply, matching Python's unanswered-tail behavior. No Rust
change was needed: the earlier implementation already matched. Native tests
cover buffered and all three streamed modes, failure then success, and the
pinned comparison checks persisted roles and content.

Fresh requests now derive their session ID as described under "Gateway
implicit session IDs", so a retry resumes the failed turn's session instead of
opening a new one.

## Imported session lineage

Single and batch Python snapshot imports store parent session IDs and start
and end timestamps in the same transaction as messages. Imports also preserve
the Python session source label, title, model, end reason, and the input,
output, cache-read, cache-write, and reasoning token counters. Older schemas can
omit these columns, and the destination table gains missing columns inside the
import transaction. The pinned session-import comparison covers exact IDs,
lineage, timestamp, title, model, end-reason, and counter preservation, and
rollback.

Python session `model_config` is preserved as validated JSON object text in
profile metadata. An absent column or NULL remains optional. It is available
for migration fidelity without reconfiguring the active Rust model.

Imports also carry `estimated_cost_usd`, `actual_cost_usd`,
`cost_status`, `cost_source`, `pricing_version`, `billing_provider`,
`billing_base_url`, `billing_mode` and `api_call_count` into the same columns
the durable usage accounting writes, so later calls keep adding to imported
totals. They also carry `cwd`, `git_branch`, `git_repo_root`, `user_id`,
`session_key`, `chat_id`, `chat_type`, `thread_id`, `display_name` and
`origin_json`, and store `message_count` and `tool_call_count` derived from the
imported messages as upstream's import does. Live appends keep both counters
current inside the append transaction, as upstream's `_bump_session_counters`
does: each message adds one to `message_count` and each assistant tool call adds
one to `tool_call_count`. A session with no metadata row gets one stamped with
`started_at`; NULL counters are recounted from the stored messages.
`last_activity_at` heartbeats are not ported. Missing source columns stay NULL;
a wrongly typed value (non-text, negative count, non-finite cost, invalid
`origin_json`) rejects the whole import with an error naming the session and
column. The `system_prompt` column is imported as stored, so a resumed imported
session sends its original Python prompt (see Built-in persistent memory). Model
config, archive/pin flags, activity and compression state remain open.

Imports also store each message's timestamp, token count, finish reason,
reasoning, reasoning content, and reasoning details in nullable columns on the
Rust `messages` table, added in place to older destination tables. Absent
columns or NULL values stay NULL. A non-numeric timestamp, a negative or
non-integer token count, a non-text finish reason or reasoning field, or
reasoning details that are not valid JSON rejects the whole import with an
error naming the row and field, and nothing is written. The preserved values
are stored beside the message payload. The optional `codex_reasoning_items`
column is imported the same way (it must hold a JSON array).

Imported assistant turns carry one private `hermes.imported_reasoning` item
(the three text/JSON columns) plus the stored Responses reasoning items in the
existing `reasoning` list, and each adapter replays what its wire reads, as
upstream does at the pinned commit. Chat Completions follows
`reasoning_replay_route` / `apply_reasoning_content_policy`, keyed on the
endpoint host and model (the provider id is not known to the adapter): strict
hosts (Mistral, Groq, Cerebras, SambaNova) get no reasoning key; Fireworks gets
`reasoning_content`; OpenRouter-style gateways get `reasoning_content`,
`reasoning` and `reasoning_details`; Novita/MiniMax-style vendors get
`reasoning_content` plus details; local, LAN and Ollama/Upstage hosts get
`reasoning_content` and `reasoning`; other hosts get `reasoning_content` only.
A non-blank `reasoning_content` wins over `reasoning`, private
`*.native_assistant` details are filtered, and must-echo routes (Kimi, DeepSeek,
MiMo hosts or models) pad a missing value with a single space on every
assistant turn unless the route is strict. Messages replays the
`thinking`/`redacted_thinking` entries of `reasoning_details` before the turn's
text and tool calls, else (must-echo routes) a thinking block built from
`reasoning_content` with the legacy pad, then applies
`_manage_thinking_signatures` per route: Kimi as-is, DeepSeek unsigned only,
native Anthropic and MiniMax signed blocks (unsigned readable thinking demoted
to text; history before the in-flight tool loop kept only for models that
preserve prior thinking), and unknown relays strip all thinking. Responses
replays the encrypted items from `codex_reasoning_items` exactly as live
captured items and ignores the text columns. Tests:
`crates/cli/tests/import_reasoning_replay.rs` (import, resume and assert the
outgoing body per adapter), unit tests in
`crates/cli/src/model/reasoning_replay.rs`, and the sqlite import tests. Open:
provider-id-keyed routes and runtime field-rejection learning, `model.reasoning_echo`
opt-in, the imported `anthropic_content_blocks` and `codex_message_items` sidecars (live Anthropic turns now store and replay `anthropic_content_blocks`), Bedrock
and Vertex/Azure platform endpoints, Gemini and profile-declared carriers,
Bedrock issuer stamps, rejected-signature suppression, and `reasoning_details`
string sanitization.

## Read-only cron listing

`hermes cron list` reads the selected profile’s cron store. The pinned
comparison verifies effective pause state, labels, and disabled-job filtering
with `--all`. Rust also supports JSON output and refuses linked cron paths.
Scheduling, execution history, delivery, and write commands remain open.

## Horizontal whitespace patch matching

After literal and line-trimmed matching, the patch tool can match spaces and
tabs as a single run. It maps matches back to original byte spans and preserves
file indentation where the pinned matcher re-anchors it. The Rust implementation
uses a forward scan and checks the output size before allocation. The pinned
patch comparison covers whitespace runs, indentation, and unchanged bytes.

## Escape-normalized patch matching

The patch tool can match literal newline, tab, and carriage-return escapes
against actual control characters after earlier strategies miss. It refuses
ewline-break drift and only normalizes replacement tab or carriage return
escapes when the anchor and matched text support it. The pinned comparison
checks unchanged bytes after refusal and accepted tab and carriage-return
edits. Quote and backslash drift guards and pre-match autocorrection remain open.

## Already-applied patch recovery

After a fuzzy-match failure, the patch tool reports a no-op if the file already
contains the exact replacement text of sufficient length and the old text is
absent. The pinned comparison covers ambiguity and misses, unchanged file
bytes, and continued refusal of a blind overwrite. Size errors remain errors.

## Profile details

`hermes profile show NAME` displays the resolved profile name, path, model,
the `profile.yaml` description when set, and regular-file presence for `.env`
and `SOUL.md`. It does not open those two files. The pinned comparison checks the shared output fields. Provider
labels, service status, skills, aliases, and distributions remain open.

## Setup dump

`hermes dump` prints a copy-pasteable support summary: package version and target, profile
name and home, model/provider, the effective terminal backend with a `TERMINAL_ENV` override
note, API-key presence for the upstream catalog (optionally redacted prefixes with
`--show-keys`), toolsets, MCP-server count, memory provider, configured platforms, cron job
counts, skill counts and non-default config overrides. Evidence:
`dump_cli::{dump_reports_the_supported_setup_fields_without_secrets,
show_keys_masks_credentials}` and `dump_cmd` unit tests. Upstream source:
`hermes_cli/dump.py::run_dump` at the pinned commit. Open gaps: gateway process status, git
provenance, credential-pool key detection, shell-versus-`.env` key warnings, Python/openai
SDK versions, platform/plugin discovery and redacted fallback-provider projections.

## Shell completion

`hermes completion bash|zsh|fish` walks the live clap parser and prints an upstream-style
completion script: top-level subcommands, each subcommand's subcommands or flags, and
profile-name completion after `-p`/`--profile` and for profile actions that take a positional
name. Evidence: `completion::tests::{bash_contains_the_completion_function_and_register,
bash_syntax_is_valid, profile_actions_complete_profile_names, top_level_commands_and_subcommands_appear}`
(`bash_syntax_is_valid` runs `bash -n`). Upstream source: `hermes_cli/completion.py` and
`hermes_cli/subcommands/completion.py` at the pinned commit. Open gap: the profile directory
is the upstream `~/.hermes/profiles` default, not the selected Rust state directory.

## Provider registry breadth

The built-in provider registry now carries the upstream chat-completions-compatible
plugins in addition to `openai` (legacy alias of `openrouter`), `anthropic` and
`openrouter`: DeepSeek, Fireworks, NVIDIA, Hugging Face, Ollama Cloud, Alibaba
(international and China), Z.AI, MiniMax (global and China), Xiaomi, Novita,
DeepInfra, GMI, StepFun, Upstage, Arcee, Nebius Token Factory, Vercel AI Gateway,
Nous, Qwen OAuth, KiloCode, OpenCode Zen/Go, xAI, LM Studio, Meta Model API and Ramp Router. Each entry records the
upstream plugin's name, aliases, endpoint, primary credential variable and
base-URL override where declared. `--provider` routes resolve names and aliases
through the registry, and the endpoint host selects the wire mode (xAI, Meta Model API and Ramp Router are
Responses; MiniMax's `/anthropic` endpoint is Messages; LM Studio stays Chat Completions). Evidence:
`registry::tests::{builtin_profiles_have_unique_names_and_routable_aliases,
provider_hosts_select_the_upstream_wire_mode}`. Upstream sources:
`plugins/model-providers/*/__init__.py` at the pinned commit. Open gaps: model
catalogs and default auxiliary models, provider request quirks (DeepSeek thinking
extras, LM Studio reasoning options, TokenHub effort), Vertex/Bedrock/Azure
adapters, OAuth and credential-pool providers, dynamic endpoints (LM Studio,
TokenHub, Router, Meta), and the model picker/capability tables.

## Profile configuration CLI

`hermes config path`, `env-path`, `get`, `set`, `unset`, `show`, `edit` and `check`
read and edit the selected profile. `get` merges the bundled upstream
`DEFAULT_CONFIG` (generated from the pinned `hermes_cli/config_defaults.py`)
with the raw `config.yaml`, navigates escaped-dot and greedy literal dotted
paths, and masks credential-shaped values unless `--raw` or
`security.redact_secrets: false`; credential-shaped environment names read the
profile `.env` before the process environment. `set` coerces scalar words,
integers, floats, list/mapping literals and multi-line YAML, refuses malformed
or shape-mismatched values, redirects bare `model` to `model.default`, and
replaces a whole mapping section only with `--force`. The text writer edits the
addressed block lines so comments and top-level key order survive, then
re-parses and verifies the effective value before replacing the file.
Credential-shaped keys write the profile `.env` instead, preserving its comments.
`unset` removes the addressed leaf and its nested block. `check` reports missing
optional environment variables and schema keys. `migrate` fills missing
`DEFAULT_CONFIG` keys with their defaults, preserves comments, stamps the latest
`_config_version`, reports missing optional environment variables and refuses a file written by
a newer build. Upstream sources:
`hermes_cli/subcommands/config.py`, `hermes_cli/config.py` (`config_command`,
`get_config_value`, `set_config_value`, `unset_config_value`, `_split_key_path`,
`_get_nested`, `_set_nested`, `_unset_nested`, `_coerce_config_set_value`),
`hermes_cli/config_show.py`, `hermes_cli/config_set_scalars.py` and
`hermes_cli/config_defaults.py`. Evidence: `document` unit tests and
`config_cli::{paths_and_defaults_are_reported,
set_get_and_unset_nested_keys_preserve_comments,
structured_literals_and_json_output_round_trip, credentials_are_masked_unless_raw,
environment_settings_route_to_the_profile_env_file,
bare_model_redirects_and_sections_need_force,
check_lists_missing_optional_env_and_schema_keys,
migrate_fills_missing_schema_keys_and_stamps_the_version}`.
`config get` and `config show` read `${VAR}` / `${env:VAR}` references expanded from the selected
profile's `.env` and the process environment; unresolved and non-env sources stay verbatim and
editing keeps the raw template. Evidence:
`credentials::tests::config_refs_expand_env_and_keep_unknown_and_non_env_refs` and
`config_cli::config_get_expands_config_env_refs_and_preserves_templates`.
Open gaps: per-version migrations and retired-key removal, managed-scope pins, external secret
sources beyond `${env:VAR}`, env routing beyond credential-shaped names, terminal env bridges, the
live-gateway notification, check diagnostics, scalar-as-one-item list slots, fresh-file boilerplate
on `edit`, and exact `show` rendering.

## Profile credentials and environment

The selected profile's `.env` is read (regular, non-link file up to 1 MiB; BOM and latin-1
fallback) with python-dotenv syntax: `export`, comments, quoted multi-line values, bare keys
ignored, malformed lines skipped. As upstream `load_hermes_dotenv`, a non-blank `.env` value
beats the process environment; a blank or absent one falls through. `HERMES_HOME`,
`HERMES_MANAGED_DIR`, `GATEWAY_STATUS_REPORT_URL` and `HERMES_INSTALL_STATE_DIR` are launch-only
and never read from `.env`. Non-ASCII is stripped from `*_API_KEY`/`_TOKEN`/`_SECRET`/`_KEY`
values. `${VAR}`, `${VAR:-default}`, `${VAR-default}` and `$VAR` expand in file order against the
process environment and the file's earlier lines (earlier lines win, `\$` escapes a dollar sign,
an unresolved reference is empty). The process environment is never mutated; no other profile's
file is opened. All three provider adapters, the Firecrawl settings, the gateway `API_SERVER_*`
settings and `HERMES_YOLO_MODE` resolve through this one resolver; the ambient Anthropic and
OpenAI key host scoping is unchanged. `profile show` still never opens `.env`. Evidence:
`credentials::tests::{dotenv_values_expand_references_in_file_order,
dotenv_references_fall_back_to_the_process_and_defaults,
empty_reference_values_take_the_colon_default,
a_dash_default_keeps_an_empty_earlier_value_empty,
forward_references_see_the_process_not_later_lines,
credential_values_lose_non_ascii_after_interpolation}` and
`config_cli::config_check_resolves_dotenv_interpolation`. Open gaps: project-directory `.env`,
`.op.env`, external secret sources, managed `.env`, `${VAR}`/`${env:VAR}` expansion in
`config.yaml`, and credentials stored in `config.yaml`.

## Profile persona prompt

Buffered and streamed Chat Completions CLI turns load a bounded UTF-8
`SOUL.md` from the selected profile and send it as the leading system
message. The persona stays out of the stored transcript. Linked files and
distribution profiles with a persona are refused. Pinned wire comparisons
cover named-profile selection, streamed and buffered turns, and a missing
persona. Anthropic Messages sends the persona in the top-level `system`
field, while Responses uses `instructions`. Pinned comparisons cover
buffered and streamed requests, tool replay, and no-persona cases. Distribution
ownership rules, contextual truncation, legacy roster handling, and
injection scanning remain open.

## Profile-local skill discovery

`hermes skills list` reads bounded metadata from the selected profile’s
`skills/` tree and supports JSON output. Local directory and file opens
refuse links. The pinned catalog comparison checks shared name, description,
and category fields. `--enabled-only` follows global and platform disable lists.
The `all` and `local` sources expose profile-local results. The hub and builtin
source flags return empty results until their catalogs are ported. Skill
installation remains open.

## Model-facing skills tools

`--toolset skills` (and the gateway default, `platform_toolsets.api_server` including
`skills`) offers upstream's `skills_list` and `skill_view` with the pinned schemas.
`skills_list` returns name, description and category of enabled, platform-compatible skills
sorted by category then name, with the optional `category` filter and upstream's empty
message. `skill_view` resolves a name, directory name or relative path (a duplicate name is
refused as ambiguous, `plugin:skill` falls back to `plugin/skill`) and returns SKILL.md with
tags, related skills, linked `references`, `templates`, `assets` and `scripts` and the
`metadata` and `compatibility` fields. A second call with `file_path` reads one linked file.
Absolute paths, `..` components and symbolic links are refused with upstream's error texts,
a missing file lists `available_files`, and disabled or unsupported skills return upstream's
errors. Files over the 256 KiB skill cap are refused; that text is a Rust addition. Output
uses Python `json.dumps` separators and key order.

The persisted per-session system prompt gains upstream's `## Skills` index between the tool
guidance and the memory blocks, only when a skills tool is offered. Rows are grouped by
category, one-skill categories print a bare row, descriptions are clipped at a word boundary
to `skills.index_desc_limit` (60 to 1024, default 60), and `metadata.hermes` activation
conditions follow the offered tools. A `chat -q` session uses the shorter one-shot wording.
The index is built once and persisted, so later skill edits do not change a stored prompt.

Also open for the read tools: plugin, external and project skill roots and tiers, readiness
reporting (`required_environment_variables` are always empty and `setup_needed` false), SKILL.md
preprocessing, the discovery cache, usage counters, view de-duplication, `skills.auto_load`, and
the hermes-agent help guidance.

## Model-facing `skill_manage`

The `skills` toolset also offers upstream's `skill_manage` (order `skills_list`, `skill_view`,
`skill_manage`) with the pinned schema: one advertised `operations` array of per-action shapes
(`create`, `patch` targeted or full rewrite, `write_file`, `remove_file`, `delete`). The legacy
flat single-op shape and the `edit` alias are still accepted. The schema description's
description-width follows `skills.index_desc_limit`. Batches (max 20 ops) validate every op shape
and the one-destructive-op-per-file clobber rule before any effect, then snapshot every touched
skill and restore all of them on the first failure (`failed_index`, `completed_before_failure`,
`all touched skills rolled back`); `delete` must be the sole op. Name (`^[a-z0-9][a-z0-9._-]*$`,
64 chars), category, frontmatter (name and description mapping, 1024-char description, non-empty
body), the 60..1024 `skills.index_desc_limit` description budget, the 100,000-char SKILL.md cap,
the 1 MiB supporting-file cap, `references|templates|scripts|assets` file paths and upstream's
error texts, shape hints for a text slot filled in the wrong action, and patch matching (the
`patch` tool's exact, line-trimmed, whitespace, escape and similarity chain, with `file_preview`
on a miss) follow upstream. Every open, read, rename and delete goes through no-follow directory
handles, so a symlinked skill, category, support directory or file is refused with `Path escapes
allowed directory: symbolic links are not followed`; writes use a temporary file plus rename. A
delete refuses `hermes-agent` and skills flagged `pinned` in `skills/.usage.json`, validates
`absorbed_into`, and removes an emptied category directory.

The tool is classified as an external effect (durable checkpoint). Upstream's `skills.write_approval`
(default off) stages the call under `pending/skills/<id>.json` and returns `staged`, `pending_id`,
`gist` and the review message instead of writing. The opt-in `skills.guard_agent_created` scan
reuses the memory threat patterns on the written text (only findings the write introduces block).
When `skill_manage` is offered the tool guidance gains `SKILLS_GUIDANCE` and the memory guidance
switches to the "Skills come first" wording; the `## Skills` index text is unconditional upstream
and unchanged.

Deviations: `remove_file SKILL.md` is refused (upstream would delete the manifest), a
`<other>/SKILL.md` file path is refused instead of creating a nested skill, a `.`-component file
path is normalized as Python does. Open: the curator guards (locks, pinned
sidecar writes, ownership ledger, archive-on-delete, `absorbed_into` consolidation rules), the
usage and audit ledgers and prompt-cache clearing, `skills.create_dir` and external roots, the
advisory skill linter (`lint_warnings`), upstream's `skills_guard` scanner (pattern set and
report text), cross-profile not-found hints, a cross-process lock (the lock is in-process), YAML
parse-error detail, and `system_prompt_preview` fidelity for non-ASCII widths.

Staged writes are reviewed in the interactive CLI with `/skills pending`, `approve|apply <id|all>`,
`reject|deny|drop <id|all>`, `diff <id>` and `approval|mode [on|off]` (upstream
`write_approval_commands.py`: same listing, usage, `Approved N skills write(s).`/`Failed:` and
`Rejected ...` texts). `diff` prints the full content of a create, a unified diff against the
on-disk file for edit, patch and write_file (a patch is folded through the same matcher approval
runs, else `(patch would fail: ...)`), and per-op sections for a staged batch that diff against
earlier ops. Approval replays the payload through `skill_manage` itself with only the staging gate
bypassed, so validation, size limits and no-follow handling apply; a failed replay keeps its
record. Record ids must be plain file names. `approval on|off` persists `skills.write_approval` via
`set_config_value`, re-reads it to verify, and replies `skills.write_approval set to 'on'.` /
`Failed to set skills.write_approval: ...`; the `skill_manage` gate reads the config per call, so it
takes effect in the running session (CLI and gateway share the handler). Deviations: other `/skills`
subcommands answer `not supported by this port yet`; the gateway `/skills` review answers a buffered (non-stream) chat message starting `/skills` before any model turn (gate-off notice unless writes are staged, unknown-subcommand reply, `diff` cut at 3000 chars with the pending-file pointer; the API key is the only identity so upstream's per-sender slash gate, off without `allow_admin_from`, does not apply; streaming and messaging platforms are not ported); the gateway `/memory` answers the same way through the shared memory review (no gate-off notice or diff upstream; `approval on|off` is persisted to `memory.write_approval` and read back); the `[auto]` tag renders for
`background_review` records but the port has no background reviewer that writes them; upstream has no `hermes skills`
pending subcommands, so none were added.

Interactive `chat` without `--toolset` offers the toolsets named by the profile's
`platform_toolsets.cli` (todo, memory and skills when unset, or `hermes-cli`/`hermes`), as
upstream's CLI does; any `--toolset` flag replaces that default. Deviation: the workspace-bound
`file` and `terminal` toolsets and `web` are only offered through their explicit flags.

Authenticated gateway chat uses the same profile persona reader in all three
provider modes. The pinned gateway comparison verifies that unauthorized
requests do not read the persona, request fields cannot override it, and the
persona stays out of stored history.

## Hard-wrapped patch anchors

The hard-wrap fallback (`whitespace_collapsed`) collapses every Python `\s+` run,
Unicode whitespace included (NBSP, U+0085, U+2000 family, U+3000, `\x1c`-`\x1f`),
to one space on both sides and maps the result back to original byte spans, so
Unicode-whitespace occurrences count toward ambiguity like any other. A pattern
with leading or trailing whitespace is declined. Original layout, rival anchors
and unchanged bytes around the span are preserved.

## Unicode-normalized patch anchors

The `unicode_normalized` fallback runs after `escape_normalized` and before
hard-wrap, as upstream orders it (fuzzy_match.py lines 240-250, chain at 311-322).
Both sides are mapped through the pinned `UNICODE_MAP` (smart quotes, dashes,
ellipsis, minus, NBSP and the Zs space family); an exact then a line-trimmed
match is mapped back to original byte spans, dropping matches that start inside
an expansion such as an em dash. Replacement keeps each region's typography by
applying only the old-to-new edits, using a port of `difflib.SequenceMatcher`
opcodes (autojunk included), then re-indents as the other fuzzy strategies do.
Ambiguity is refused without `replace_all`. The Rust-specific refusal for
overlapping line-trimmed windows is kept (upstream would splice them). The
upstream `indentation_flexible` and `trimmed_boundary` strategies can never fire
after `line_trimmed` fails (their match sets are subsets of it), so they are not
ported separately. Upstream's quote/backslash escape-drift checks for non-exact
strategies remain open.

## Similarity patch strategies

`block_anchor` then `context_aware` run last, after every precise strategy
missed (fuzzy_match.py lines 253-310, tiering at 326-330). `block_anchor`
needs at least two pattern lines, normalizes Unicode on both sides, requires
the stripped first and last lines to match, and scores the middle lines with
`SequenceMatcher.ratio()` (the ported opcode matcher): at least 0.50 for a sole
anchored candidate, 0.70 when several compete; a two-line pattern needs no
score. `context_aware` needs the first line, last line and every non-blank
line to be at least 0.80 similar after stripping. Spans cover whole lines and
reuse the fuzzy re-indent and `\\n` drift guard. More than one approximate
match is refused, and `replace_all` never applies to them (it reports the
strategy name).

## read_file gutter recovery in patches

When no precise strategy (exact through hard-wrap) matches the raw `old_string`,
a verbatim read_file paste is stripped before the similarity tier runs
(fuzzy_match.py lines 481-555). The strip needs every non-blank line numbered,
strictly consecutive numbers (blank lines may lose their prefix but consume a
number) and at least two numbered lines; one numbered line is allowed but then
matches only whole lines (`line_trimmed`). Recovery is skipped when the stripped
text is blank or the file itself has `N|` lines. `new_string` is stripped with a
one-line minimum; a partly numbered `new_string` is refused with the pinned
`GUTTER_NEW_STRING_ERROR`, and identical stripped strings with the identical-strings
error. Only precise strategies may match the stripped text, never similarity.
A success adds `GUTTER_STRIPPED_NOTE` to the `note` (before any boundary note);
a miss appends `GUTTER_MISS_SUFFIX` to the no-match error. Targeted patch and V4A
hunks (including the context-hint retry window and validation) share this path.
Gaps: the gutter regex uses ASCII digits (Python `\d` also accepts other Unicode digits).

## Context compaction

Rust compacts model history with the pinned upstream default (lean tail mode).
Config keys are `compression.enabled`, `threshold` (0.50), `threshold_tokens`,
`protect_first_n` (3), `protect_last_n` (20) and `model.context_length`
(256,000 when unset, upstream's fallback) and `model.max_tokens`. Before each
model call the runtime estimates the history like `estimate_messages_tokens_rough`
(ceil UTF-8 bytes / 4 over each upstream-shaped message dict, CJK counted per
character) and compacts at `threshold_tokens`: the ratio is floored at 0.75
below a 512K window, the 64K minimum is capped at 85% of the input window, and
`threshold_tokens` lowers it.

The window keeps the first `protect_first_n` messages (none after a prior
handoff), a tail sized by the lean budget (2.5% of the window, clamped to
10K-25K tokens and to half the trigger), anchors on the newest user turn and
assistant reply, and never splits a tool-call group. The summarizer receives
`[system, typed turns..., user]` with no tools: real roles are preserved so tool
output cannot pose as a user turn. The reply becomes a handoff row with the
upstream prefix and end marker, placed to alternate roles or merged into the
first tail row. Orphaned tool results are dropped and unanswered calls stripped.

The replacement history is stored in a `compactions` table next to the
unchanged `messages` rows; `transcript` still shows every row. A resumed
session reads the newest compaction plus the rows after it. One compaction is
attempted per turn; a failed summary follows the failure fallback below. Compare with:

```sh
cargo build --locked -p hermes-cli
/tmp/hermes-venv-gw/bin/python tests/compare_compaction.py \
  --upstream /path/to/hermes-upstream --rust-binary target/debug/hermes
```

The summary call is one non-streaming, tool-less request with no output cap added.
Chat Completions sends `{model, messages}`. Anthropic Messages sends
`build_anthropic_kwargs` output for `[system, ...]` with `max_tokens=None`: `system`
text, the model's output limit as `max_tokens`, and tool calls and results rewritten
as assistant text (`tool_history_for_request`, since the request declares no tools).
Responses sends `_CodexCompletionsAdapter` output: `instructions` from the system
message, the shared chat-to-Responses `input`, and `store: false` (no `include`,
`reasoning` or tools). Each adapter keeps its own endpoint and credential rules. The
gateway (`hermes gateway`) compacts like upstream's agent loop: persisted when the
model sees the whole stored session, in memory for this turn when the client supplied
history. Compare the request bodies with:

```sh
/tmp/hermes-venv-gw/bin/python tests/compare_compaction_native.py \
  --upstream /path/to/hermes-upstream --rust-binary target/debug/hermes
```

Other upstream strategies are recorded as open: `tail_mode: legacy`
(0.20 x threshold tail), micro-compaction, native Responses compaction,
external context engines and per-model `model_thresholds`.

## Compaction summary-failure fallback and anti-thrash state

When the summary request fails, compaction follows upstream's `_on_summary_failure`
and `compress()`. Access/quota (401, 402, 403, quota), network (connection,
TLS), truncated and empty-content failures, an empty reply, and the first two
overloads abort: the history is sent unchanged and nothing is stored. Any other
failure (no provider, timeouts, bad JSON, unknown errors, the third consecutive
overload) replaces the window with the deterministic fallback summary
(`_build_static_fallback_summary`: historical task from the last user ask, completed
actions, blockers, relevant files, last dropped turns, prior summary snapshot, issue
anchors) behind the normal handoff prefix. `compression.abort_on_summary_failure: true`
turns every failure into an abort.

Each failure arms a cooldown that blocks further automatic compaction: 600s with no
provider, timeouts 60/300/900s on a ladder (truncation has its own ladder), 30s for
bad JSON, network and empty content, otherwise 60s; a longer live deadline is never
shortened and the error text is kept. A healthy summary clears the cooldown and the
ladders. A completed boundary arms the real-usage verdict: the next provider-reported
prompt size at or above the trigger adds an ineffective strike, one below clears the
strikes. A replacement that would not shrink the estimate is rejected before commit
with one strike. Two strikes block automatic compaction; after 300s a probe runs with
the count lowered to one strike. The fallback streak counts consecutive fallbacks.

The state lives in a durable `compaction_guards` row per session (wall-clock times),
so a new process resumes the same cooldown, strikes and recovery window. Tests:
`crates/runtime/tests/compaction.rs`, `compaction/guard.rs` unit tests and
`crates/sqlite/tests/compaction_guard.rs`. Not covered by a pinned Python
comparison.

Classification follows `_classify_summary_failure` and `_is_summary_access_or_quota_error`:
the Chat Completions, Anthropic Messages and Responses adapters return a typed
`ModelFailure` (kind, HTTP status, usage) inside the `AdapterError`, and the guard reads
the status and kind first. 401/402/403 are access (never 429, which is `rate_limit`);
408/429/502/504 or a timeout are the timeout ladder; 503/529 are overload; a connection or
certificate failure is terminal network; an invalid body is JSON decode; an empty or
`finish_reason=length` response is empty or truncated. The upstream quota and credential
markers and the `timeout`, `expecting value`, `empty content`, `overloaded` texts are still
read as upstream does; the broader legacy text markers (`401`, `forbidden`, `connection`,
`truncated` ...) apply only to errors an adapter did not type (the fixture model, tests).

A distinct summary model is `auxiliary.compression.model` when `provider` is `auto` and no
`base_url` or `api_key` is set (the pinned defaults have no `compression.summary_model`
key). Summary calls then go to that model on the main endpoint. When it fails with
anything but no-provider, the failure state is cleared and the main model retries once at
once (`_fallback_to_main_for_compression`); an access error on the first attempt stays
terminal. Spend of both attempts, and of any call that got a response but failed
validation (empty, truncated), is recorded under the `compression` task.

A structural no-op (no window, nothing eligible) arms a 300s backoff without an
ineffectiveness strike and lifts as soon as the transcript has more messages. Two fallbacks
in a row bench the summary model: the window is compacted with the deterministic fallback
(no reason text) without a call, streak-neutral, with one probe per 300s window. One
ineffectiveness strike and a middle window under 10% of the trigger skip the call the same
way. Neither skip honors `abort_on_summary_failure`. The backoff, the probe deadline and the
streak persist in the guard row (upstream keeps the backoff in memory on a compressor that
outlives the turn; a turn here is a fresh load).

Custom providers (`hermes_cli/config_providers.py`, `runtime_provider_custom.py`,
`auxiliary_client._resolve_named_custom_branch`): `providers:` entries are scanned before the
legacy `custom_providers:` list, both deduplicated by provider key and by (name, URL, model).
A name matches an entry by `custom_provider_aliases` (lower-cased name or key, spaces to `-`,
`custom:` prefixed or bare); `auto`/empty match nothing; a canonical built-in name
(`openai`, `anthropic`, `openrouter`) is claimed only by a `providers:` entry under that key.
`enabled: false` hides an entry; entries need a name and a URL (`base_url`, `url` or `api`,
camelCase accepted). The route is `model.provider` (main model, chat, gateway and cron) or
`auxiliary.compression.provider`. An explicit `--base-url`/`--api-mode` or route `base_url`/
`api_key` composes over the entry. Key order: explicit key, inline `api_key`, `key_env`
(which beats an unusable placeholder inline key; a declared but unset variable warns), else
`no-key-required` with a warning. An unrecognised `api_mode` is ignored and the URL decides.
`extra_headers` ride on every request. A `custom_providers` mapping warns and yields no legacy
entry. Differences: `key_cmd` is never run, credential pools and host-gated env keys are not
consulted, `extra_body`, TLS settings and `session_affinity_header` are not applied, and a
`model.provider` that names no entry keeps the plain `model.base_url` route instead of
upstream's unknown-provider error. `inherit_from` belongs to plugin auxiliary tasks upstream
(it never applies to `compression`) and is not ported.

Open: other `auxiliary.compression` provider kinds (OAuth, pool), `message.refusal` and prose refusal detection,
`classify_api_error`'s body-text verdicts (billing and context-overflow wording on a
status the guard does not recognise), the Codex stall class, tool-result summaries inside
the fallback, and the gateway hygiene cooldown rows.

## Pure cron due planning primitives

`hermes_runtime::cron_planning` provides deterministic, side-effect-free planning
for normalized interval and one-shot occurrences. It computes elapsed-time interval
advances, one-shot recovery grace, interval grace, and tentative due/missed plans.
The caller supplies effective catch-up policy, eligibility after claim and occurrence
checks, and any one-shot hold or outage extension. A plan is not authorization to
execute: a scheduler must persist repairs and claims and enforce fencing atomically.
`plan_cron_due` adds tentative due/missed and provisional advancement for the
supported numeric cron subset in a supplied IANA timezone. The caller supplies
resolved effective grace, including upstream cadence and cache behavior, and must
verify that a nonmanual stored occurrence matches the expression. A failed cron advance
returns `NeedsRecovery` instead of assuming a dispatch is safe. Resolving naive
timestamps, missing or stale next-run recovery, job store access, scheduler
integration, ledger writes, execution and delivery remain unimplemented. No
scheduler is activated by these primitives.

## Durable cron claim groundwork

`hermes_sqlite::SqliteCronClaims` stores one claim per job in the selected Rust
profile's SQLite state. Concurrent attempts are serialized by SQLite; an opaque
token makes a stale release unable to remove a later claim. Claims survive reopen
and never expire automatically. Recovery requires an explicit release of the observed
claim after the caller resolves whether the previous execution may still be running
or produced effects. Release does not mark completion or suppress a later duplicate. An explicit finish
atomically records success or failure for the exact claim and releases it. A terminal
outcome survives reopen and prevents a new claim for that job and occurrence; a
stale token cannot finish a later claim. The caller must normalize occurrence IDs,
check eligibility, and coordinate job state updates before any future dispatch. This API
alone is not a dispatch fence and does not authorize execution or delivery.

The pinned Python reference (`cron/jobs.py::claim_job_for_fire`, `claim_dispatch`,
`mark_job_run` and `_claim_is_live`, at `403e21026342e4fb5856fee10926213e10b9e678`)
uses the locked JSON job store, owner and timestamp claims, expiry and liveness
checks, and coordinates claim state with job scheduling and completion. This Rust
groundwork intentionally does not claim Python parity or interoperate with that
store. It has no TTL, heartbeat, owner liveness, one-shot dispatch counter, job
updates, or atomic coordination with the JSON job store. Rust tests cover concurrent
claim attempts, reopen, explicit release, terminal outcomes and stale-token rejection; no Python
differential test applies to this distinct storage contract.

## Explicit cron scheduler tick

`hermes cron tick --enable-scheduler-tick --confirm-python-scheduler-stopped` performs
one scheduler pass over the profile's `cron/jobs.json` (upstream `cron/scheduler.py`
tick and `cron/jobs.py::get_due_jobs`, `mark_job_run`, pinned `403e210`). Both flags
are required; nothing starts it implicitly, it never loops, and it has no outbound
delivery, so cron stays inactive until cutover. `--now` supplies a fake clock for tests.
Supported jobs are those of `cron run` (prompt-only one-shot, interval, numeric cron)
plus `catch_up`, `grace_minutes`, `repeat`, and the status fields the tick itself
writes. Per job, a bad record is reported and skipped without stopping siblings.

Semantics: missing `next_run_at` is recovered; a stored cron occurrence off the
expression lattice is re-anchored without firing; an already finished occurrence is
advanced past, never replayed; the pure planners decide due/missed. Within grace a job
fires. Beyond it, recurring jobs with catch-up (job flag, else on unless
`grace_minutes` is set) fire once with the next run fast-forwarded and
`last_dispatch.kind = catch_up`; without catch-up they skip to the next slot. A
one-shot more than 120 seconds late runs only with `catch_up: true`; otherwise it is
retired as `completed` with `last_status = missed`. A recurring job's `next_run_at`
is advanced and `last_dispatch` stamped before dispatch, then recomputed from the
completion time with `last_run_at`, `last_status`, `last_error`, `failure_streak`,
`last_failure` and `repeat.completed`; one-shots and exhausted repeat limits become
`enabled: false, state: completed`.

Claims: each fired occurrence is claimed durably (timestamped, SQLite `claimed_at`),
the turn runs through the same path as `cron run`, and the exact claim is finished
with its outcome. A claim older than `--claim-ttl-seconds` (default 1800, upstream's
one-shot TTL) or dated in the future is stale: the tick finishes it as failed, which
fences that occurrence from replay (at-most-once), and continues. Fresh claims, and
claims with no timestamp (written before this column existed), block the job and
need `cron resolve`. Liveness of the old owner is not checked, so keep the TTL above
the longest run.

Interop with `cron run`: the explicit run accepts every field the tick writes
(`last_dispatch`, `last_error`, `last_failure`, any `failure_streak`, `last_status`
of `ok`, `error` or `missed`, `grace_minutes`, `repeat` with a positive `times` not yet
reached). A `completed` job (retired one-shot or exhausted repeat) is refused with
"job is completed"; a one-shot with `last_run_at` is refused as already run.

Open: Python ledger rows (`missed xN`, executions, incidents), `cron.catch_up_missed`
config, dispatch-hold and outage grace extension, timezone-migration repair,
unreachable-model and quota retry ladders, `manual_run_at`/extra fires, claim
heartbeats, completed one-shot retention sweep, cron cadence cache, scripts, skills,
toolsets, delivery, and cross-process locking of `jobs.json` against Python.
Tests: `crates/cli/tests/cron_tick.rs`, `crates/sqlite/tests/cron_claims.rs`; no
Python differential test applies to this tick.

## Numeric cron expression calculation

`hermes_runtime::cron_expression` computes the next occurrence without starting
scheduling or delivery. It supports five fields with numeric values, three-letter month and weekday
names, wildcards, lists, ascending ranges, and steps, using IANA wall time and the pinned Python fold and
gap behavior. Standard aliases from `@yearly` through `@hourly`, including `@annually`
and `@midnight`, expand into five-field forms. Expressions with longer names,
unsupported aliases, equal or descending ranges,
weekday 7 with a step, steps starting at the field maximum, seconds, years, and special day modifiers are rejected
explicitly. An impossible schedule returns a separate no-occurrence error after
50 years. The generated reference fixtures use croniter 6.2.4 and the pinned
`cron/jobs.py::compute_next_run` wall-clock algorithm; timezone database versions
can affect historical or future transitions. Recovery and dispatch remain separate.

## Explicit prompt-only cron execution

`hermes cron run JOB --confirm-python-scheduler-stopped` runs one explicitly
selected profile job's current `next_run_at` occurrence using the configured model,
with no tools or outbound delivery. It supports prompt-only one-shot, positive
interval, and supported five-field numeric cron schedules with offset-qualified
timestamps. For cron, the stored occurrence must be minute-aligned and reproducible
from the expression in the job's IANA `timezone` or the profile's configured
`timezone:`; absent or invalid zones, unsupported cron syntax, and mismatches are
refused before a claim. The occurrence is normalized to UTC. Rust claims and terminal outcomes prevent
replaying that occurrence, including after a failure or restart. `cron outcome JOB`
shows its Rust outcome without requiring the job to be runnable. Supply
`--occurrence TIMESTAMP` to inspect a prior occurrence or a deleted job.
A session setup failure before dispatch releases the exact claim; a failed or
stale release is reported for manual recovery. The model response goes to stdout after the turn and outcome
are committed, and the session ID appears on stderr.

The JSON job store remains unchanged: this command does not advance intervals,
retire one-shot jobs, or coordinate with Python's scheduler. Stop the Python scheduler
for the entire operation and reconcile its job state before restarting it; otherwise
Python can dispatch the same occurrence. A new JSON `next_run_at` is required before
an interval can be run again. This narrow manual mode is not Python scheduler parity,
and does not implement scripts, skills, toolsets, delivery, catch-up, or automatic
scheduling. No approval is needed because no tools are exposed.

An interruption can leave a permanent claim, even if the session committed. Inspect
`cron claim JOB` and the printed `cron-TOKEN` session with `hermes transcript`, and
verify the original process has stopped. Then use `cron resolve JOB --token TOKEN
--outcome succeeded|failed --confirm-stopped` to fence the occurrence with the
operator's chosen terminal outcome. Resolving a live claim can incorrectly fence an
active execution; neither command detects process liveness. Failed occurrences remain
fenced and require an intentional new occurrence rather than an automatic retry.

## Tool-result projection during compaction

Compaction projects old tool results before choosing the window with the pinned
upstream one-line summaries. The summarizer reads original rows, and the
retained window uses the projected rows; the source transcript is unchanged.
Specialized stubs exist for `terminal` (command, exit code, output line count,
and the last output line on failure), `read_file`, `write_file`, `search_files`
(`total_count`), `patch` (replace or V4A shape), `memory`, `todo_list` and
`process_manage` (non-zero exits other than a kill are marked `FAILED`). Every
tool gets the ` FAILED: <error>` suffix for an `error` or `success: false`
payload, and a call an approval or write guard refused (`BLOCKED`, `blocked`,
`pending_approval`) becomes the upstream "BLOCKED, not run" line with the
no-consent warning. Other tools get the generic stub; one with several
arguments, or a nested argument, keeps its full result because argument order
and Python reprs are not preserved. The pinned comparison covers fourteen
specialized, failed and refused cases. Results of tools the port does not have
(browser, web, delegate, execute_code, skills, vision, clarify, cronjob),
duplicate-result back-references, archive pointers and multimodal payloads
remain open. `crates/runtime/src/compaction/summarize.rs` unit tests cover each
summarizer.

## System prompt rebuild at the compaction boundary

After a compaction commits, the stored session system prompt is rebuilt, as
`_rebuild_system_prompt_at_boundary` does: the persona is read again, the memory
blocks are reloaded from disk (replacing the frozen load-time snapshot or a
legacy pinned one), the new text replaces the `system_prompt` column, and the
running model swaps it in, keeping any request-level system text layered after
it. An unchanged prompt writes nothing and leaves the model alone. A gateway turn
that supplies its own history compacts for that turn only and keeps its prompt.
Tool-schema refresh, the `_retain_seeded_system_prompt` seeded-prompt path and
the drift log line are not ported. Tests: `crates/runtime/tests/compaction.rs`
(three prompt-rebuild cases) and `crates/cli/tests/compaction.rs`.

## Oversized compaction summary input

Summary requests sample oversized records in evenly spaced slices anchored
on the newest record. Gap and elision markers preserve the order of retained
data. Typed reconstruction closes tool calls across gaps and carries orphan
results as assistant data. Prior summaries are bounded separately, and the
latest user language reference still uses the full source. Pinned differential
scenarios cover oversized tool batches, sampled records, and prior summaries.

## Compacted task snapshot

After summary generation, compaction grounds the historical task section in
the latest eligible user turn being summarized. It uses the same redactor
as summary input, bounds long snapshots, and preserves other summary sections.
Synthetic-only histories do not generate a user snapshot. Pinned cases cover
canonical and legacy headings, redaction, and bounded representations.

## Uncached recurring cron grace

The pure planner can compute half-period grace from two supported IANA-local
occurrences and apply the Python floor, cap, and override rules. Transition
cases that can diverge from the supported cadence calculation return an
explicit error. Fixtures cover uncapped gaps, DST, and due-window boundaries.
The upstream cadence cache and dispatch integration remain open.

## Compaction anchor index

Lean compaction appends the pinned `_build_anchor_index` ledger: PR/issue
numbers, commit SHAs, branches, file paths, error strings, `@handles` and URLs
harvested from the compacted turns with the upstream patterns. Each category is
ranked by frequency then recency, capped, deduplicated, trimmed of trailing
punctuation, filtered for the session-owner noise handles, and cut off together
with every later category once the 7,000-character budget is exceeded. The
whole section is redacted and an existing anchor heading is preserved. The
pinned comparison checks the issue line. Unit tests cover every category, the
caps and the budget cut-off. Skill-scaffold user turns (`/skill`, bundle and gateway
auto-load) are read in their typed form first (`_typed_user_text`), as they are for
the task snapshot, the focus hint and the fallback summary; the registry of
exact auto-load payloads has no producer here, so only the footer-based boundary
applies. The pinned comparison does not yet cover the other categories.

## Missing cron next-run proposals

The pure recovery helper proposes the saved one-shot instant when run status
and grace permit it, or advances a positive interval in elapsed time and
returns the result in the profile timezone. Checked arithmetic refuses
unrepresentable instants. Pinned fixtures cover grace and DST boundaries.
Store updates, scheduling, and naive timestamp recovery remain open.

## Configured MCP server inventory

The read-only `hermes mcp list` command reports server names, transport kind,
filter counts, and enabled status from the selected profile. The pinned
comparison covers explicit empty include filters and legacy disabled settings.
URLs, commands, headers, and environment values stay out of the output.
Connection, discovery, subprocess, and tool invocation paths remain open.

## Built-in persistent memory

Upstream sources: `tools/memory_tool.py`, `tools/memory_tool_store.py`,
`approval/threat_patterns.py`, `agent/system_prompt.py` (`_memory_parts`,
`_tool_guidance_block`) and `agent/prompt_builder.py` (`build_memory_guidance`).

The `memory` tool (toolset `memory`, `hermes chat --toolset memory`, and by default
the gateway like `hermes-api-server`) edits `<profile>/memories/MEMORY.md` and
`USER.md`. Entries are joined by `\n§\n`; limits come from
`memory.memory_char_limit` (2200) and `memory.user_char_limit` (1375), and
`memory.memory_enabled` / `memory.user_profile_enabled` (default on) disable a
store and narrow the schema's target enum. The schema, error texts, and JSON result
shape (key order, Python separators) follow upstream. Actions are `add`, `patch` and
`remove`, as a one-item or multi-item `operations` batch or the legacy top-level
shape; `replace` is refused with upstream's text because the pinned tool no longer
offers it. Verified behavior: exact-then-typography-folded unique matching with
closest-entry hints, duplicate adds ignored, batches all-or-nothing against the
final budget, refusal to empty a store except by one lone remove, overflow errors
with current entries, the three-failures-per-turn terminal result, drift refusal
with a `.bak.<ts>` snapshot for oversized free-form text, a whole-store lock,
atomic writes, and strict-scope injection and exfiltration scanning (including
invisible Unicode) on adds and patched entries. Poisoned entries already on disk
become a `[BLOCKED: ...]` placeholder in the prompt snapshot only.

Prompt placement matches upstream: the session prompt is SOUL.md, then the memory
guidance (only when the tool is offered), then the MEMORY.md and USER.md blocks;
request system text (gateway `system` messages, run `instructions`) is appended
after it at send time and never stored, as upstream's ephemeral prompt is. The
blocks are read once when the prompt is assembled, so a write mid-turn changes
the files but not the prompt.

The assembled prompt is persisted once per session in
`session_metadata.system_prompt` (first writer wins) and reused verbatim on every
later turn for the CLI (`chat --resume`), the gateway (Chat Completions, runs,
explicit, named and derived session IDs) and cron (each run is a new session and
stores what it sent). It is rebuilt and re-persisted only when the stored text is
NULL or empty, as upstream does. A new session reads SOUL.md and the memory files
fresh; a write in one session reaches only later sessions. Python snapshot
imports carry the `system_prompt` column, so an imported session resumes with its
original prompt. `memory_snapshot` is now redundant and no longer written; rows
that only have it (older Rust builds) still resume: the pinned blocks seed the
rebuilt prompt, which is then stored. Chat Completions, Anthropic Messages and
Responses all send the same text, and the blocks are sent whenever a store is
enabled, as upstream does without the tool.

Ported: the threat scan NFKC-folds content (`unicode-normalization`) before matching, so full-width variants such as `ｉｇｎｏｒｅ` hit; invisible code points are still checked on the raw text.

Open gaps: write-approval gating and staged writes, the background-review delete
gate, external memory
providers, `/memory` commands and nudges, hosted-feature denial, persisting the
whole system prompt per session (Rust pins only the memory blocks; persona and
guidance are rebuilt each turn, and cron runs do not pin), upstream's creation of the `memories/` directory at load (Rust creates it on first
write), error-text length bounding, and following symlinked store files (Rust
refuses them). Unit tests cover each action and error path; CLI tests cover the
prompt order for all three adapters, disabled stores, and the frozen snapshot.

## Session listing

Upstream: `hermes_cli/sessions_cmd.py::_listing_scope` / `_cmd_list` and
`persistence.sqlite.conversation._store.sessions.list_sessions_rich`.
Rust: `hermes sessions list` in `crates/cli/src/main.rs`, backed by the
read-only `hermes_sqlite::list_sessions` query.

Ported: list only the selected Rust profile; default limit 20, bounded to
1–200; default excludes automated sources (`cron`, `webhook`, `push`,
`kanban`, `tool`, `oneshot`) and zero-message rows; `--source` selects one
source and includes its empty rows; `--all` includes all sources and empty
rows. Results are ordered by latest message timestamp, message sequence when
timestamps are absent, then stored end/start time, descending, with session ID
as a stable tie-breaker. Output uses only
IDs, stored counts, source, title, and activity time; transcript contents are
not selected. A missing database prints `No sessions found.` and does not
create a profile database. SQLite journal, WAL, or SHM sidecars cause a refusal
so the command does not trigger journal recovery or read a partial WAL state.

Coverage: CLI fixtures check default source/empty filtering, explicit source,
`--all`, ordering, limit validation, transcript privacy, missing database, and
unchanged database bytes. The pinned Python `SessionDB` uses a separate schema
and storage location; this Rust command lists only the Rust profile store, so
there is no direct same-database CLI differential. Its selection rules and
ordering were compared against the pinned `_listing_scope` contract.

Open gaps: upstream also projects compression-lineage tips and inherited
activity, filters hidden/archived rows and child/delegate sessions, maps local
gateway surfaces, and prints previews/workspace labels/relative times. Rust
currently shows each stored session row with metadata available in its own
schema. Listing is not available for the upstream Python database until that
store is explicitly imported.

## Session stats

Upstream: `hermes_cli/sessions_cmd.py::_cmd_stats` at the pinned commit. Rust:
`hermes sessions stats`, backed by the read-only `hermes_sqlite::session_stats` query.

Ported: total sessions (excluding `archived`/`auto_archived` rows when those columns exist),
total stored message rows, per-source session counts for `cli`, `telegram`, `discord`,
`whatsapp` and `slack` (only non-zero sources print), and database size in MiB. A missing
database prints zero totals without creating it; journal/WAL/SHM sidecars cause a refusal.
No message content is selected. Evidence:
`hermes_sqlite::stats_tests::{counts_sessions_messages_and_sources,archived_sessions_are_excluded_when_columns_exist,a_missing_database_is_empty}`
and CLI `sessions_stats::{reports_session_message_source_counts_and_size,a_missing_database_reports_zero_without_creating_it}`.

Open gaps: upstream counts through its own session/message repositories (source filtering and
archived defaults) and formats sizes from its store location; the Rust schema counts stored
rows directly and does not project lineage.

## Memory CLI

Upstream: `hermes_cli/main_agent_cmds.py::cmd_memory` (`off`, `reset`) and
`hermes_cli/memory_setup.py::cmd_status` at the pinned commit. Rust: `hermes memory status|off|reset`
in `crates/cli/src/memory_cmd.rs`.

Ported: `status` shows MEMORY.md/USER.md enablement, memory-tool availability from the CLI
toolset and built-in store flags, and the configured provider (or `(none — built-in only)`);
`off` clears `memory.provider` through the comment-preserving config editor; `reset` lists the
existing MEMORY.md/USER.md files with sizes, gates deletion on a typed `yes` or `--yes`,
honours `--target all|memory|user`, refuses non-regular files and reports an empty store.
Evidence: `memory_cli::{status_reports_built_in_settings_and_provider,
off_clears_the_provider_and_keeps_comments,reset_deletes_selected_files_after_confirmation,
reset_reports_nothing_to_do_when_files_are_absent}`.

Open gaps: external provider setup/status plugin details, managed providers, provider
configuration writes and `setup` remain unported.

## Log viewer

Upstream: `hermes_cli/logs.py` (`tail_log`, `list_logs`, `_LineFilter`) and
`hermes_cli/subcommands/logs.py` at the pinned commit. Rust: `hermes logs` in
`crates/cli/src/logs_cmd.rs`.

Ported: the known log names, `list` with sizes and ages, last-N tailing with chunked reads for
files over 1 MiB, level/session/`--since`/component filters, unstamped continuation lines
inheriting the record verdict above them, and a live `--follow` loop. Evidence:
`logs_cli::{list_reports_log_files_with_sizes,tail_prints_the_last_lines_and_a_header,
level_session_and_component_filters_keep_continuations,since_shows_only_recent_records,
unknown_names_and_missing_files_fail_with_actionable_text}`.

Open gaps: the Rust port does not write these logs yet; the root-home `update`/`handoff` logs
are read from the selected profile rather than the default root; canonical logger-name mapping
is skipped; `--follow` is implemented but not covered by an automated test.

## Delivery ledger store

Upstream: `gateway/delivery_ledger.py` (`record_obligation`, `mark_attempting`, `mark_delivered`,
`mark_failed`, stale/terminal pruning) at the pinned commit. Rust: `SqliteDeliveryLedger` in
`crates/sqlite/src/delivery_ledger.rs`.

Ported: profile-scoped durable rows with `pending`, `attempting`, `delivered`, `failed` and
`abandoned` states; one attempt per `mark_attempting`; a failed attempt records its error and
retry time and abandons at the three-attempt cap; due rows are ordered oldest first; rows left
`attempting` by a dead gateway are recovered as `failed` with a retry time; stale rows expire
to `abandoned` and old delivered/abandoned rows are pruned. Evidence:
`delivery_ledger::tests::{records_attempts_and_delivers,failures_retry_and_abandon_at_the_cap,
due_rows_respect_the_retry_time_and_order,interrupted_rows_are_recovered_and_stale_rows_expire}`; `delivery::tests::ledgered_delivery_records_success_and_failure` covers the router recording obligation, attempt and delivered/failed outcomes.

Open gaps: upstream owner-pid and process-start liveness, coordination claims, redelivery
markers (`Recovered reply`, reconnect and flood), backoff tiers, flood-control retry parsing and
the redelivery policy on top of the router wiring.

## Terminal config

Upstream: `hermes_cli/config_defaults.py` (`terminal.*`) and `tools/terminal_tool.py`
(`_get_env_config`, `_parse_env_var`) at the pinned commit. Rust: `TerminalConfig` in
`crates/config/src/terminal.rs`.

Ported: typed reads for `terminal.backend`, `timeout`, `cwd`, `home_mode`, `lifetime_seconds`,
`process_wait_auto_notify`, `client_env_passthrough` and `docker_mount_cwd_to_workspace` with
their upstream defaults; malformed scalars keep their own default instead of failing the
section. `terminal.timeout` is wired as the default command timeout when a call omits one.
Evidence: `terminal::tests::{defaults_to_local,reads_the_backend,reads_timeout_and_cwd,
reads_flags_lifetime_and_passthrough}` and `terminal::tests::profile_timeout_sets_the_default_for_calls_without_one`.

Open gaps: `terminal.cwd` is parsed but the local tool keeps the workspace cwd; `home_mode`,
`lifetime_seconds`, `client_env_passthrough` and `docker_mount_cwd_to_workspace` await Docker,
SSH and Modal backends; `process_wait_auto_notify` awaits the wait/poll notification path; the
`TERMINAL_ENV` bridge and the remaining `terminal.*` keys (`temp_dir`, `env_passthrough`,
`modal_mode`, `degraded_mode`, grace and oneshot waits) remain open.

## Status command

Upstream: `hermes_cli/status.py` (`show_status`, `_render_summary`, `_SECTIONS`) and
`hermes_cli/subcommands/status.py` at the pinned commit. Rust: `hermes status` in
`crates/cli/src/status_cmd.rs`.

Ported: the banner and one-screen summary (model, provider, authenticated provider names from
key presence, gateway, configured platforms, cron jobs), plus `--full` sections for the
environment, terminal backend/timeout/cwd, the API-key catalog, platforms, cron and session
counts/size; `--deep` implies `--full` and reports that probes are not ported. Evidence:
`status_cli::{summary_reports_model_providers_platforms_and_jobs,
full_report_adds_environment_terminal_keys_and_sessions,deep_marks_the_unported_probes}`.

Open gaps: gateway process liveness and pid state, auth-provider/OAuth sections, the Nous tool
gateway, apikey-provider detail rows, platform connection probes, the footer, config drift and
deep connectivity probes.

## Backup snapshot

Upstream: `hermes_cli/backup.py` (`create_quick_snapshot`, `_QUICK_STATE_FILES`,
`run_quick_backup`) and `hermes_cli/subcommands/backup.py` at the pinned commit. Rust:
`hermes backup --quick` in `crates/cli/src/backup_cmd.rs`.

Ported: timestamped snapshot directories under `state-snapshots/`, copying the Rust profile's
critical files (`sessions.sqlite3`, `config.yaml`, `.env`, `cron/jobs.json`), a size manifest,
atomic staging and publication, label collisions with a numeric suffix, sidecar refusal for
SQLite stores, and pruning beyond the quick retention limit. Evidence:
`backup_cmd::tests::{quick_snapshot_copies_files_and_writes_a_manifest,
labels_collide_into_a_suffix_and_prune_keeps_the_newest,pruning_deletes_old_directories,
no_state_files_reports_empty_without_publishing}` and CLI
`backup_cli::{quick_snapshot_copies_state_files,labels_collide_into_a_suffix,
sidecars_and_the_unported_full_backup_fail_with_actionable_text}`.

Open gaps: the full zip backup, restore, `--output` handling, the broader upstream state-file
list (auth.json, gateway/pairing stores, kanban, projects and response stores), SQLite backup()
copying instead of a plain file copy, and snapshot restore from the CLI.

## Session search

Upstream: `tools/session_search_tool.py` (`_dispatch`, `_discover`, `_list_recent_sessions`) at
the pinned commit. Rust: `session_search` in `crates/tools/src/session_search.rs`, backed by
`hermes_sqlite::search_sessions`.

Ported: discovery scans stored message payloads case-insensitively, excludes hidden sources
(`kanban`, `subagent`, `tool`), demotes `cron` below interactive sessions, filters roles
(default `user,assistant`), ranks by matches then activity or by newest/oldest, and returns one
hit per session with a marked snippet and message id. Browse lists recent sessions through the
read-only inventory. Read/scroll/search-in-session return an explicit "not ported" error.
Evidence: `session_search::tests::{finds_sessions_and_marks_the_snippet,
newest_and_oldest_override_relevance,hidden_sources_are_excluded_and_cron_is_demoted,
a_missing_database_is_empty_and_a_missing_query_is_rejected,a_sidecar_is_refused}`;
`hermes_tools::session_search::tests::{discovery_returns_ranked_sessions_with_a_snippet,
browse_lists_recent_sessions_and_read_is_refused,missing_store_returns_empty_results}` and
`registry::tests::session_search_is_offered_in_its_toolset`.

Open gaps: FTS5 ranking and the index rebuild status, scroll/read/search-in-session shapes,
compression-lineage projection, bookends and adaptive hydration, title-match discovery,
`after`/`before`/`exclude_session_ids`, cross-profile reads, the `@session` link, tool-call
argument search and upstream snippet redaction.

## Doctor command

Upstream: `hermes_cli/doctor.py` (`run_doctor`, `DOCTOR_CHECKS`) and the `doctor_*` modules at
the pinned commit. Rust: `hermes doctor` in `crates/cli/src/doctor_cmd.rs`.

Ported: banner and checks for config.yaml parse, `.env` presence, the configured terminal
backend (unported backends are findings), session-store readability and counts, cron-store JSON
parse, installed skills, profiles on disk and configured provider keys, with a findings summary
and a non-zero exit code when issues remain. `--fix` reports that repairs are not ported and
`--ack` refuses. Evidence:
`doctor_cli::{healthy_profile_passes_every_check,invalid_config_and_unported_backend_are_issues,
sidecars_and_bad_cron_json_are_issues,fix_and_ack_report_the_unported_paths}`.

Open gaps: security advisories and acknowledgements, MCP server security, Python/SSL/package
checks, retired-model and auth-provider sections, directory/gateway/checkpoint/plugin/skills-hub
checks, external-tool discovery, API connectivity probes, automatic fixes and live checks.

## Session export

Upstream: `hermes_cli/sessions_cmd.py::_cmd_export` and `hermes_cli/session_export.py` at the
pinned commit. Rust: `hermes sessions export` in `crates/cli/src/main.rs`, reusing
`save_transcript`.

Ported: `--session-id` resolves an exact id, title or unique prefix; the stored session is opened
and rendered as JSON, JSONL, Markdown or HTML with optional `--redact` (JSON/Markdown/HTML),
written to `--output` or the default `sessions/exports/<id>.<ext>`. Evidence:
`sessions_export::{exports_json_and_markdown_with_prefix_resolution,
missing_sessions_and_bad_formats_fail_with_actionable_text,exports_jsonl_one_line_per_session}`.

Open gaps: qmd/trace formats and upload, jsonl redaction, filters (`--only`, age/source/title), lineage
selection, `--delete-after-verified`, `--force`, dry-run previews and the upstream export
projection and redaction module.

## Session delete

Upstream: `hermes_cli/sessions_cmd.py::_cmd_delete` at the pinned commit. Rust:
`hermes sessions delete` in `crates/cli/src/main.rs`, backed by `SqliteSession::delete`.

Ported: the positional session id resolves an exact id, title or unique prefix; without `--yes` it prompts
`[y/N]` and aborts on anything else; the session lease is taken before deleting messages,
compactions, compaction guards, started-tool checkpoints, metadata and model-usage rows.
Evidence: `sessions_delete::{delete_removes_the_session_with_confirmation,
delete_resolves_prefixes_and_reports_missing_sessions,deleting_a_pinned_session_warns}`.

Open gaps: gateway/authority refusals for busy or lost turns,
routing/media cleanup, the confirmation's pinned note and post-delete retention bookkeeping.

## Session pinning

Upstream: `hermes_cli/sessions_cmd.py::{_cmd_pin,_cmd_pinned}` at the pinned commit. Rust:
`hermes sessions pin|unpin|pinned` in `crates/cli/src/main.rs`, backed by
`SqliteSession::set_pinned` and the inventory query's `pinned` column.

Ported: `pin`/`unpin` take one or more positional session IDs, resolve each by exact id, title or
unique prefix, take the session lease and write the durable metadata flag, reporting failures per
id; `pinned` lists the flagged sessions as a table or JSON (id, title, source, last activity,
message count). The stored title is echoed on pin/unpin, as upstream does. Evidence:
`sessions_pin::{pin_lists_json_and_unpin,pin_reports_missing_sessions,
pin_and_unpin_print_the_session_title,pin_and_unpin_accept_multiple_ids}`.

Open gaps: auto-archive exemption, routing/media retention, pinned notes on delete/prune,
gateway/TUI pin surfaces and the pinned-aware default listing filters.

## Session rename

Upstream: `hermes_cli/sessions_cmd.py::_cmd_rename` and `hermes_cli/subcommands/sessions.py` at
the pinned commit. Rust: `hermes sessions rename` in `crates/cli/src/main.rs`, backed by
`SqliteSession::set_title`.

Ported: the positional session id resolves an exact id, title or unique prefix; the new title is trimmed,
control characters become spaces, whitespace runs collapse, empty titles and titles over 120
characters are refused, a duplicate title names the owning session, and the title is persisted
through the session lease. Evidence: `sessions_rename::rename_sanitizes_and_rejects_duplicates`.

Open gaps: gateway/TUI rename surfaces, the shared upstream title sanitizer's exact rules and
title ownership across compression lineages.

## Session optimize

Upstream: `hermes_cli/sessions_cmd.py::_cmd_optimize` at the pinned commit. Rust:
`hermes sessions optimize` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::optimize_session_store`.

Ported: `PRAGMA optimize` and `VACUUM` run on an existing profile store; a missing store is a
no-op and is never created; the store stays readable afterwards. Evidence:
`sessions_optimize::{optimize_keeps_the_store_readable,
a_missing_store_is_a_no_op_without_creating_it}`.

Open gaps: the FTS-layout rebuild, held-store force gate for a live gateway/desktop writer,
storage-size reporting and upstream's post-VACUUM verification.

## Session prune

Upstream: `hermes_cli/sessions_cmd.py::_cmd_prune_or_archive` at the pinned commit. Rust:
`hermes sessions prune` in `crates/cli/src/main.rs`, deleting through `SqliteSession::delete`.

Ported: `--older-than` accepts bare days or `h`/`d`/`w` durations; candidates are sessions whose
last activity predates the cutoff; pinned sessions are spared unless `--include-pinned`;
`--dry-run` lists them; `--yes` skips the confirmation; each candidate is deleted through its
session lease. Evidence: `sessions_prune::{prune_spares_pinned_and_keeps_recent_sessions,
invalid_age_is_rejected}`.

Open gaps: source/title/cwd/message-count filters, `archive` (flag-only), lineage pins,
routing/media retention cleanup, gateway/desktop owner routing, never-active sweeps and the
pinned-aware default listing.

## Session archive

Upstream: `hermes_cli/sessions_cmd.py::_cmd_prune_or_archive` (archive action) at the pinned
commit. Rust: `hermes sessions archive` in `crates/cli/src/main.rs`, backed by
`SqliteSession::set_archived`.

Ported: `--older-than` accepts bare days or `h`/`d`/`w` durations; candidates are sessions whose
last activity predates the cutoff; pinned sessions are always spared; `--dry-run` lists them;
`--yes` skips confirmation; each candidate's archived flag is set through its session lease.
Evidence: `sessions_archive::{archive_spares_pinned_and_sets_the_flag,invalid_age_is_rejected}`.

Open gaps: source/title/cwd/message-count filters, lineage pins, routing/media retention
cleanup, archived-row listing filters and gateway/desktop owner routing.

## Session journal mode

Upstream: `hermes_cli/sessions_cmd.py::_cmd_set_journal_mode` at the pinned commit. Rust:
`hermes sessions set-journal-mode` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::set_journal_mode`.

Ported: `delete`/`wal` switches an existing store offline through `PRAGMA journal_mode`, verifies
the mode SQLite reports, accepts `--db PATH` for another store and refuses a missing file without
creating it; `--force` notes that the holder scan is not ported. Evidence:
`sessions_journal::{switches_between_wal_and_delete,custom_store_and_missing_store_are_handled}`.

Open gaps: the Hermes-process holder scan, SQLite header verification, the forced quiet-store
path and refusing while a live gateway/dashboard holds the file.

## Media delivery policy

Upstream: `gateway/platforms/base.py::validate_media_delivery_path` and `gateway/media_policy.py`
at the pinned commit. Rust: `MediaPolicy` in `crates/gateway/src/media.rs`.

Ported: config-driven `gateway.strict`, `media_delivery_allow_dirs`, `trust_recent_files` and
`trust_recent_files_seconds`; tilde expansion; symlink resolution; regular-file requirement;
project `.env`/`.op.env`/`.envrc` refusal; cache-root and operator allowlisting; system prefixes,
home credential dirs and profile credential stores denied; strict mode requires the recency
window, non-strict allows anything outside the denylist. Evidence:
`media::tests::{cache_files_and_operator_dirs_are_allowed,env_files_and_system_paths_are_denied,
home_credentials_are_denied,strict_mode_requires_recency_and_non_strict_allows_old_files,
profile_credential_stores_are_denied}`.

Open gaps: remote sandbox media fetch, Docker container path translation, connector download
roots, kanban attachment roots, platform-specific upload caps and inbound media policy.

## Fallback chain inspection

Upstream: `hermes_cli/fallback_cmd.py` and `hermes_cli/fallback_config.py` at the pinned commit.
Rust: `hermes fallback` in `crates/cli/src/fallback_cmd.rs`.

Ported: `fallback_providers` entries are normalized (legacy `fallback_model` merged when the new
key is absent), `list` renders `model (via provider) [base_url]`, `check` verifies the provider is
registered and its credential variable resolves from the profile `.env` or process environment,
exiting non-zero when any entry is unusable, and `clear` removes both chain keys while preserving
unrelated config blocks. Evidence:
`fallback_cli::{lists_the_configured_chain_and_checks_credentials,
legacy_fallback_model_and_empty_chain_are_handled,clear_removes_the_chain_and_preserves_other_blocks}`.

Open gaps: the interactive add/remove picker, live inference probes, backend-identity
deduplication and wiring the chain into the runtime.

## Profile delete

Upstream: `hermes_cli/profiles.py` and `hermes_cli/subcommands/profile.py` (`delete`) at the
pinned commit. Rust: `hermes profile delete` in `crates/cli/src/main.rs`, backed by
`Profiles::delete`.

Ported: a named profile's directory is removed after a `[y/N]` prompt or `--yes`; the built-in
`default` and missing profiles are refused; deleting the active profile clears the active marker
so `default` becomes active. Evidence:
`profile_delete::{delete_removes_a_profile_after_confirmation,
deleting_the_active_profile_falls_back_to_default,default_and_missing_profiles_are_refused}`.

Open gaps: wrapper-script alias removal, clone/describe/rename, refusing a served profile,
post-delete credential/state cleanup and the Desktop profile surface.

## Profile rename

Upstream: `hermes_cli/profiles.py` and `hermes_cli/subcommands/profile.py` (`rename`) at the
pinned commit. Rust: `hermes profile rename` in `crates/cli/src/main.rs`, backed by
`Profiles::rename`.

Ported: the profile directory is renamed, the built-in `default`, missing profiles and an
existing target are refused, and an active profile's marker follows the new name. Evidence:
`profile_rename::{rename_moves_the_directory_and_keeps_the_active_marker,
rename_refuses_default_missing_and_existing_targets}`.

Open gaps: session/routing identity migration, wrapper-script aliases, the default profile's
display-name behavior and Desktop profile surfaces.

## Profile describe

Upstream: `hermes_cli/profile_cmd.py::_profile_describe` and `hermes_cli/profiles.py`
(`read_profile_meta`/`write_profile_meta`) at the pinned commit. Rust: `hermes profile describe`
in `crates/cli/src/main.rs`, backed by `Profiles::{read_description,set_description}`.

Ported: `describe <name>` prints the stored description or `(no description set for '<name>')`;
`--text` writes a user-authored description to `profile.yaml`, sets `description_auto: false` and
preserves other top-level keys; `default` maps to the state root. Evidence:
`profile_describe::{describe_reads_and_writes_the_profile_description,
describe_handles_default_and_missing_profiles}`.

Open gaps: auxiliary-model auto-generation, `--all`/`--overwrite` sweeps, the `[auto]` tag,
display names, bot titles and `ui_meta`.

## Auth store inspection

Upstream: `hermes_cli/auth.py` (`_load_auth_store`, provider state and credential pool) and
`hermes_cli/subcommands/auth.py` at the pinned commit. Rust: `hermes auth list|status` in
`crates/cli/src/auth_cmd.rs`.

Ported: reads the profile `auth.json`, lists provider state (`logged_in`, type, account/label,
pool count) and prints one provider's state and pool labels/priorities; `remove` deletes a pool
entry by index/id/label and `logout` clears a provider's state, both through an atomic 0600
write; no secret value is ever printed. Evidence:
`auth_cli::{list_and_status_show_labels_without_secrets,missing_and_invalid_stores_are_handled,
remove_and_logout_edit_the_store}`.

Open gaps: add/reset/priority/refresh/disconnect, OAuth device and PKCE flows,
the global-root fallback store, credential-pool locking and wiring the store into providers.

## Shell hooks inspection

Upstream: `hermes_cli/hooks.py` (`list`, `revoke`) and `agent/shell_hooks.py`
(`iter_configured_hooks`, `allowlisted_pairs`) at the pinned commit. Rust: `hermes hooks` in
`crates/cli/src/hooks_cmd.rs`.

Ported: the `hooks:` block is parsed into event/command/matcher/timeout entries, grouped by event
with the `shell-hooks-allowlist.json` consent state and `approved_at`; `revoke <command>` removes
every approval for that exact command atomically. Evidence:
`hooks_cli::{list_groups_hooks_and_shows_consent,revoke_removes_approvals_and_empty_config_is_reported,
doctor_checks_scripts_and_allowlist}`.

Open gaps: `test`, hook execution and registration, mtime drift, outbound webhooks,
event validation and the plugin-only hook list.

## Cron job edits

Upstream: `hermes_cli/subcommands/cron.py` and `cron/jobs.py` at the pinned commit. Rust:
`hermes cron remove|enable|disable` in `crates/cli/src/cron_edit.rs`.

Ported: a job is found by exact id or unique prefix; `remove` deletes it, `enable`/`disable`
flip the `enabled` flag (disable also marks it paused), `pause` stamps `paused_at`/`state`, and
`resume` clears them; the store is rewritten atomically preserving the array or
`{"jobs": [...]}` shape. Evidence:
`cron_edit::{remove_enable_and_disable_jobs,prefixes_arrays_and_errors_are_handled,
pause_and_resume_jobs}`.

Open gaps: `create`/`edit`, resume re-arming, schedule parsing and next-run computation, scripts,
skills/toolsets, delivery and catch-up flags.

## Local usage summary

Upstream: `hermes_cli/subcommands/usage.py` and the session/model usage repositories at the
pinned commit. Rust: `hermes usage` in `crates/cli/src/usage_cmd.rs`, backed by
`hermes_sqlite::usage_summary`.

Ported: aggregates `session_metadata` counters and the `session_model_usage` ledger into totals
(API calls, input/output/cache/reasoning tokens, estimated cost) plus a per-model breakdown,
with `--json` output; a missing store is empty and is never created. Evidence:
`usage_cli::{usage_reports_totals_and_models,usage_json_and_empty_store}`.

Open gaps: account usage/billing views, live pricing catalogs, actual cost, auxiliary-task
breakdown, a seed for older sessions and session retention interplay.

## Model display

Upstream: `hermes_cli/subcommands/model.py` and `hermes_cli/models.py` at the pinned commit. Rust:
`hermes model` in `crates/cli/src/model_cmd.rs`.

Ported: prints the configured `model.default` and `model.provider` (with empty/missing values
falling back to `(not set)`/`(auto)`) and the built-in provider registry with aliases and
endpoints; `--refresh` notes that live catalogs and the picker are not ported. Evidence:
`model_cli::{shows_the_current_model_and_registered_providers,defaults_and_refresh_are_reported}`.

Open gaps: the interactive picker, live `/v1/models` catalogs and disk cache, Nous login,
capability/context tables, provider labels and model switching.

## Approval verdict test

Upstream: `hermes_cli/approvals_cmd.py` (`test`) and `approval/gate.py` at the pinned commit.
Rust: `hermes approvals test` in `crates/cli/src/approvals_cmd.rs`.

Ported: evaluates a command without executing or prompting: hardline blocklist, dangerous
patterns, the profile `command_allowlist`, and `approvals.mode: off` / `HERMES_YOLO_MODE`;
prints allow/ask-approval/deny with exit codes 0/2/3 and JSON. Evidence:
`approvals_test::{verdicts_and_exit_codes_follow_the_guards,
allowlist_and_mode_off_bypass_dangerous_patterns,json_output_reports_the_verdict}`.

Open gaps: user `approvals.deny` rules, the normalized-command trace, env-type backend isolation,
compound-command complexity under yolo/off and the suggestion miner.

## Profile list

Upstream: `hermes_cli/profile_cmd.py::_profile_list` at the pinned commit. Rust: `hermes profile
list` in `crates/cli/src/main.rs`.

Ported: lists each profile with its active marker and configured `model.default` (falling back to
`—`). Evidence: `profile_list::{list_reports_each_profile_model,list_marks_a_missing_model}`.

Open gaps: gateway running/stopped, alias names, distribution name/version, shared-credential
warnings and unfinished deletes.

## Clean tool-call markers

Upstream: `hermes_cli/sessions_cmd.py::_cmd_clean_markers` and
`persistence/sqlite/conversation/_store/messages.py::purge_stale_tool_call_markers` at the pinned
commit. Rust: `hermes sessions clean-markers` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::clean_stale_tool_call_markers`.

Ported: finds active assistant tool-call payloads whose `content` is a bare `[marker]`, reports
ids under `--dry-run`, takes a `VACUUM INTO` backup before writing, clears only the `content`
field and leaves the calls intact; `--no-backup` skips the snapshot. Evidence:
`sessions_clean_markers::{dry_run_reports_and_apply_clears_with_a_backup,
no_backup_and_missing_store_are_handled}`.

Open gaps: the upstream `role`/`tool_calls` column shape (Rust payload JSON), the exact marker
regex boundary and backup retention.

## Profile clone

Upstream: `hermes_cli/profile_cmd.py` (`create --clone`) and `hermes_cli/profiles.py` at the
pinned commit. Rust: `hermes profile create --clone` in `crates/cli/src/main.rs`, backed by
`Profiles::create_cloned`.

Ported: creates the profile and copies the selected profile's `config.yaml`, `.env`, `SOUL.md`
and `skills/` tree; sessions, auth and messaging channels are not copied. Evidence:
`profile_clone::{clone_copies_config_env_soul_and_skills,plain_create_does_not_copy}`.

Open gaps: `--clone-all`, `--clone-from`, `--clone-channels`, `--no-skills`, `--no-credentials`,
`--isolated-auth`, `--sync-imports` and wrapper aliases.

## Cron create

Upstream: `hermes_cli/cron.py::cron_create` and `cron/jobs.py::{parse_schedule,create_job,
compute_next_run}` at the pinned commit. Rust: `hermes cron create` in
`crates/cli/src/cron_edit.rs`.

Ported: parses interval (`30m`, `every 2h`), one-shot (`in 30m`, ISO timestamp) and five-field
cron schedules; computes the first `next_run_at` in the profile timezone (UTC when unset);
rejects one-shots outside the 120s grace window; defaults `deliver` to `local`, derives the name
from the prompt, normalizes `--repeat` (once defaults to 1) and appends a prompt-only job to
`cron/jobs.json` atomically while preserving the array or `{"jobs": [...]}` shape; `--paused`
creates a paused job. Evidence:
`cron_create::{interval_create_appends_a_prompt_only_job,cron_expression_and_one_shot_schedules_are_stored,
paused_repeat_and_the_add_alias_are_supported,existing_store_shapes_are_preserved,
invalid_and_unsupported_inputs_are_rejected}`.

Open gaps: natural weekday phrases (`every monday 9am`), six-field cron expressions, skills,
scripts, monitors, model/provider pins, workdir, catch-up/wrap knobs, per-job timezone and
grace overrides, non-local delivery, gateway-lifecycle guards and the scheduler ownership check.

## Cron edit

Upstream: `hermes_cli/cron.py::cron_edit` and `cron/jobs.py::{update_job,
_apply_schedule_update,_rederive_repeat_for_schedule_change}` at the pinned commit. Rust:
`hermes cron edit` in `crates/cli/src/cron_edit.rs`.

Ported: resolves a job by exact id or unique prefix; updates `prompt`, `name` and local `deliver`;
reparses an edited schedule, refreshes `schedule_display` and recomputes `next_run_at` in the
profile timezone (paused jobs keep `next_run_at`); rejects past one-shots outside the grace
window; re-derives the repeat default when the schedule kind flips (once -> 1, recurring ->
forever) unless `--repeat` is given, preserving the completed counter; refuses schedule edits on
finished jobs. Evidence:
`cron_edit_job::{prompt_name_and_deliver_update_without_touching_the_schedule,
schedule_edits_recompute_the_next_run_and_rederive_repeat,explicit_repeat_wins_and_keeps_the_completed_counter,
paused_jobs_accept_schedules_without_a_next_run,rejected_edits_and_prefix_resolution,
finished_jobs_refuse_schedule_edits}`.

Open gaps: skills add/remove/clear, scripts, monitors, model/provider pins, continuity,
workdir, catch-up/wrap knobs, per-job timezone and grace overrides, non-local delivery and the
pending-slot/quota-hold cleanup.

## Cron doctor

Upstream: `hermes_cli/cron.py::{cron_doctor,_cron_doctor_issues_for_job}` at the pinned commit.
Rust: `hermes cron doctor` in `crates/cli/src/cron_doctor.rs`.

Ported: scans enabled jobs read-only and reports failed last runs, delivery errors and unverified
targets, late/catch-up dispatches with formatted lateness, missed fires, missing or overdue
`next_run_at` (15-minute grace, invalid timestamps called out), no-agent jobs without a script,
missing/out-of-tree scripts, missing workdirs, invalid IANA timezones and unusable
`grace_minutes` (including the non-cron warning); prints a summary and exits non-zero on
findings. Evidence:
`cron_doctor::{healthy_and_empty_stores_report_no_issues,
failures_delivery_and_overdue_runs_are_reported,
missing_next_run_missed_fire_and_scripts_are_reported,
healthy_scripts_and_disabled_jobs_are_skipped,timezone_workdir_and_grace_values_are_checked,
invalid_next_run_timestamps_are_reported}`.

Open gaps: gateway liveness/pid checks, quota holds, incident records, script interpreter
checks, legacy naive timestamps and the store-health probe.

## Cron notepad

Upstream: `cron/notepad.py` and `hermes_cli/cron.py::cron_notepad` at the pinned commit. Rust:
`hermes cron notepad` in `crates/cli/src/cron_notepad_cmd.rs`, backed by
`hermes_sqlite::CronNotepad`.

Ported: durable per-job key/value storage in `cron/notepad.db`; `list` prints entries sorted by
key with their updated timestamp, `get` prints a value (exit 1 when absent), `set` upserts with
the upstream caps (128-character keys, 16 KiB values, 64 KiB per job, oversized writes leave the
store untouched) and `delete` removes a key (exit 1 when absent); `cron remove` clears the
removed job's keys. Evidence:
`cron_notepad::{set_get_list_and_delete_round_trip,usage_errors_are_reported,
size_caps_reject_oversized_writes_and_leave_the_store_untouched,
removing_a_job_clears_its_notepad}`.

Open gaps: injecting the notepad section into the job prompt, profile-zone timestamps, the
Python store's transaction/lock wrapper and multiplexed-profile path resolution.

## Cron status

Upstream: `hermes_cli/cron.py::{cron_status,_print_active_jobs_summary}` at the pinned commit.
Rust: `hermes cron status` in `crates/cli/src/cron_status.rs`.

Ported: prints the number of due runs not fired, a liveness gap note, the active-job count and
the earliest upcoming `next_run_at` ordered by instant (an OVERDUE warning after the 15-minute
grace), and late/catch-up dispatches with their lateness. Disabled jobs are excluded. Evidence:
`cron_status::{empty_stores_report_no_active_jobs,healthy_jobs_report_the_earliest_next_run,
overdue_jobs_are_called_out_with_lateness,late_and_catch_up_dispatches_are_listed,
invalid_next_run_stamps_do_not_hide_the_active_count}`.

Open gaps: gateway pid/lock/multiplexer liveness, ticker heartbeat freshness, external cron
providers, store-health reporting and the profile's scheduler restart guidance.

## Cron list

Upstream: `hermes_cli/cron.py::{cron_list,_job_rows,_job_warnings,_next_run_row,
_last_run_display,_dispatch_display}` at the pinned commit. Rust: `hermes cron list` in
`crates/cli/src/cron_list.rs`.

Ported: lists active jobs (or every job with `--all`) with an effective state badge, name,
schedule, repeat budget (`completed/times` or `∞`), a next-run row that turns into an Overdue
warning after the 15-minute grace, delivery target, optional skills/script/monitor/no-agent/
timezone/grace/workdir/interpreter rows, last-run status (ok, queued, delivery-failed or
error plus a failure streak), dispatch timing (on time or late/catch-up with lateness), the
latest execution summary, and delivery/fire warnings; `--json` exposes the extended fields.
Evidence: `cron_list::{rows_include_repeat_deliver_and_optional_fields,
forever_repeat_and_overdue_rows_are_rendered,last_run_dispatch_and_execution_rows_are_rendered,
delivery_and_fire_warnings_are_printed,json_output_includes_the_extended_fields,
all_flag_includes_disabled_jobs}`.

Open gaps: the boxed banner, the gateway-not-running warning, store-health probing, monitor
`last_changed_at`, and Python's rich color rendering.

## MCP add and remove

Upstream: `hermes_cli/mcp_config.py::{cmd_mcp_add,cmd_mcp_remove,_save_mcp_server}` at the pinned
commit. Rust: `hermes mcp add|remove` in `crates/cli/src/mcp_cmd.rs`.

Ported: `add` writes one `mcp_servers.<name>` entry with either an http(s) `url` or a stdio
`command` plus optional `args`, marks it enabled and preserves unrelated config blocks and
comments; it refuses duplicate names, conflicting transports, non-http(s) URLs, empty commands,
`--args` with `--url` and names outside `[A-Za-z0-9_-]`. `remove`/`rm` deletes exactly one entry
and errors when the name is absent. Evidence:
`mcp_add_remove::{add_url_and_stdio_entries_then_list_them,remove_deletes_only_the_named_entry,
invalid_and_conflicting_adds_are_rejected,removing_a_missing_server_is_rejected}`.

Open gaps: connection probing and tool discovery/selection, `--auth`/OAuth tokens and login,
presets, `--env`, `--connect-timeout`, suspicious-entry validation, overwrite confirmation,
catalog installs, plugin/run-elsewhere guards and OAuth cleanup on remove.

## Auth reset and priority

Upstream: `hermes_cli/auth_commands.py::{auth_reset_command,auth_priority_command}` and
`agent/credential_pool_admin.py::{reset_status,reset_statuses,move_entry,resolve_target}` at the
pinned commit. Rust: `hermes auth reset` and `auth priority` in `crates/cli/src/auth_cmd.rs`.

Ported: `reset` clears `last_status`, timestamps, error codes/messages, model cooldowns/kinds
and `extra.failure_reason` on every stale entry (or one target resolved by exact id, 1-based
digit index or unique case-insensitive label), stamps `status_cleared_at` and reports the count
or credential. `priority` resolves the same targets, moves the entry to a clamped zero-based
position, renumbers the pool contiguously and warns on stderr when the request was clamped.
Evidence: `auth_reset_priority::{reset_all_clears_every_stale_entry,
reset_one_target_by_index_id_and_label,priority_reorders_and_renumbers_the_pool,
priority_clamps_and_rejects_bad_targets}`.

Open gaps: the disk-recency merge and `status_cleared_ids`, provider-specific seed ordering
(anthropic manual-first), pool-strategy notes, OAuth grant healing, plugin dispatch and secret
scope handling.

## Sessions list filters

Upstream: `hermes_cli/sessions_cmd.py::_cmd_list` and `hermes_cli/timefmt.py::relative_time` at
the pinned commit. Rust: `hermes sessions list` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::list_sessions`.

Ported: bounded read-only listing ordered by last activity with the default automated/empty
filter and `--all`/`--source`; `--title` case-insensitive substring filtering; `--workspace`
matching the git repo root or cwd by path substring or basename, with a Workspace column shown
when any row carries one; and relative last-active rendering (`just now`, `Nm ago`, `Nh ago`,
`yesterday`, `Nd ago`, older dates). Evidence:
`sessions_list::{lists_recent_human_sessions_and_respects_all_source_and_limit,
workspace_and_title_filters_and_columns,last_active_uses_relative_time,
missing_database_is_empty_and_named_profile_is_scoped,
rejects_bad_limits_and_sqlite_sidecars_without_creating_database}`.

Open gaps: preview text, workspace-aware title layouts, message-count/token/cost filters,
`--newer-than`/`--before`/`--after`, branch/model/provider/user/chat filters and lineage
deduplication.

## Credential-pool key presence

Upstream: `hermes_cli/credential_presence.py::pool_holds_credential_for` and its use in
`hermes_cli/dump.py::_api_key_lines` at the pinned commit. Rust: shared
`dump_cmd::pool_holds_credential`, used by `hermes dump`, `hermes status` and `hermes doctor`.

Ported: when an env variable is absent, the provider behind it is resolved through the built-in
profile registry (plus the OpenRouter/Nous special cases) and the profile `auth.json`
credential pool is checked for a non-empty `access_token` or `agent_key`. Matching keys render
`set (auth pool)` in dump (also under `--show-keys`), count as configured providers/keys in
status, and contribute to doctor's configured-key count; secrets are never printed. A missing or
unreadable `auth.json` degrades to env-only reporting. Evidence:
`auth_pool_presence::{dump_reports_auth_pool_keys_without_secrets,
status_and_doctor_count_auth_pool_providers,missing_or_unreadable_auth_json_falls_back_to_env_only}`.

Open gaps: persisted `env:VAR` references that outlive the variable, exhaustion cooldowns,
custom/plugin providers and the shell-versus-`.env` warning.

## Hooks doctor mtime drift

Upstream: `hermes_cli/hooks.py::{_doctor_one,_mtime_drift}` at the pinned commit. Rust:
`hermes hooks doctor` in `crates/cli/src/hooks_cmd.rs`.

Ported: in addition to script presence/exec bit and allowlist status, doctor compares the
approval entry's `script_mtime_at_approval` ISO stamp with the script's current mtime and reports
`script modified since approval (was ..., now ...)` when the file is newer; unchanged or unstamped
entries stay clean. Evidence: `hooks_cli::doctor_reports_script_mtime_drift`.

Open gaps: interpreter-prefixed script paths, synthetic JSON smoke tests, hook execution,
approval-time mtime stamping, drift warnings in `hooks list` and outbound webhooks.

## Sessions JSONL redaction

Upstream: `hermes_cli/sessions_cmd.py::_cmd_export` (`_redact`) and
`hermes_cli/session_export_md.py::redact_session_data` at the pinned commit. Rust:
`hermes sessions export --format jsonl --redact` in `crates/cli/src/main.rs`, reusing
`save_transcript::redact_value`.

Ported: JSONL exports now accept `--redact`, walking every string in the snapshot through
`hermes_tools::redact::file_line` (provider tokens such as `sk-...` and credential headers)
before writing the single-line session object; the id and message structure are preserved.
Evidence: `sessions_export::exports_jsonl_one_line_per_session`.

Open gaps: the prompt-only `--only user-prompts` projection, qmd/trace formats, multi-session
filters, upload and delete-after-verified.

## Hooks test

Upstream: `hermes_cli/hooks.py::{_cmd_test,_print_run_result,_DEFAULT_PAYLOADS}` and
`agent/shell_hooks.py::{run_once,_spawn,_serialize_payload}` at the pinned commit. Rust:
`hermes hooks test` in `crates/cli/src/hooks_cmd.rs`.

Ported: fires the configured hooks for 17 synthetic events (tool calls, LLM/API/auxiliary
calls, session lifecycle, verification, curator and subagent stop), building the wire payload
(`hook_event_name`, `tool_name`, `tool_input`, `session_id`, `cwd`, `profile`, `extra`) and
merging `--payload-file` objects; `--for-tool` overrides the tool name and applies full-match
regex matchers on tool-call events; each hook reports exit code, elapsed time, stdout/stderr
(capped at 400 characters) or timeout. Unknown events and missing hooks print an actionable
message. Evidence: `hooks_cli::{test_fires_the_hook_with_the_synthetic_payload,
test_applies_tool_matchers_and_payload_files,test_reports_unknown_events_and_missing_hooks,
test_enforces_the_hook_timeout}`.

Open gaps: the remaining `VALID_HOOKS` events, parsed hook directives (block/modify/approve),
quoted command-line splitting, secret-scrubbed environments, process-group kills and the full
`_evaluate_result` wire-shape rendering.

## Hooks doctor smoke test

Upstream: `hermes_cli/hooks.py::_doctor_one` (steps 3-4) at the pinned commit. Rust:
`hermes hooks doctor` in `crates/cli/src/hooks_cmd.rs`.

Ported: after script presence/exec bit, allowlist status and mtime drift, doctor fires
allowlisted runnable scripts once with the event's synthetic payload and flags a timeout,
execution error or non-empty stdout that is not valid JSON; empty stdout is accepted as
observer-only. Unapproved hooks print `skipped JSON smoke test — not allowlisted yet` and are
never executed. Evidence: `hooks_cli::{doctor_smoke_tests_allowlisted_runnable_hooks,
doctor_skips_smoke_tests_for_unapproved_hooks,doctor_reports_script_mtime_drift}`.

Open gaps: interpreter-prefixed script detection, the per-check detail lines, parsed directives
and secret scrubbing/process-group kills.

## Config show display and backend details

Upstream: `hermes_cli/config_show.py::{_show_model_section,_show_display_section,
_show_terminal_section,_show_compression_section}` at the pinned commit. Rust: `hermes config
show` in `crates/cli/src/config_cmd.rs`.

Ported: adds the active `display.personality` (or `none`), the `user_message_preview`
first/last line counts, and backend-specific terminal lines: docker image, modal image/token,
daytona image/API key, vercel image/auth and ssh host/user, with defaults from the bundled
config. Evidence: `config_cli::show_reports_personality_preview_and_backend_details`.

Open gaps: the managed-scope banner, stale `HERMES_MAX_ITERATIONS` warnings, voice/other
sections, active-personality plugin lookup and `config show` color rendering.

## Sessions archive and prune filters

Upstream: `hermes_cli/sessions_cmd.py` archive/prune handlers and
`hermes_cli/session_filters.py::build_prune_filters` at the pinned commit. Rust:
`hermes sessions archive/prune --source/--title` in `crates/cli/src/main.rs`.

Ported: both commands accept `--source` (exact) and `--title` (case-insensitive substring)
filters before the age cutoff, pinned sparing, dry-run preview and confirmation/`--yes`; archive
sets the flag through each session lease and prune deletes matching sessions through theirs.
Evidence: `sessions_archive::archive_filters_by_source_and_title`,
`sessions_prune::prune_filters_by_source_and_title`.

Open gaps: `--cwd`, message/token/cost/model/provider/user/chat filters, `--include-archived`,
`--never-active`, lineage pins and routing/media cleanup.

## Sessions user-prompts export

Upstream: `hermes_cli/session_export.py::{iter_user_prompt_records,render_sessions_export}`
and `hermes_cli/subcommands/sessions.py` (`--only`) at the pinned commit. Rust:
`hermes sessions export --format jsonl --only user-prompts` in `crates/cli/src/main.rs`.

Ported: filters the loaded session to user-authored messages and builds one prompt record with
`session_id`, one-based `index`, `created_at` (null when the Rust message carries no timestamp),
`role: "user"` and `text`; `--redact` scrubs provider tokens in each record. JSONL writes one
record per line, JSON writes the record array, markdown writes `# User prompts for session <id>`
with numbered `timestamp unavailable` sections, and HTML writes the same view as escaped
articles. Evidence: `sessions_export::exports_only_user_prompts_as_jsonl_records`.

Open gaps: `created_at` from message timestamps, `message_id`/`event_id` fields, multi-session
filters and trace/qmd exports.

## Auth add API key

Upstream: `hermes_cli/auth_commands.py::{auth_add_command,_add_api_key_credential}` at the
pinned commit. Rust: `hermes auth add --type api-key` in `crates/cli/src/auth_cmd.rs`.

Ported: appends a manual API-key credential to the provider's `auth.json` pool, canonicalizing
provider aliases through the built-in registry, defaulting the label to `api-key-N`, storing the
provider, id, label, `auth_type`, priority, source, access token and base URL, and printing
`Added <provider> credential #N: "<label>"` without echoing the key; `--priority` moves the new
entry and renumbers the pool. `auth list`/`status` now include pool-only providers. Evidence:
`auth_add::{add_creates_auth_json_and_stores_the_api_key_entry,
add_canonicalizes_aliases_and_defaults_the_label,add_with_priority_reorders_the_pool,
add_rejects_oauth_missing_keys_and_unknown_providers}`.

Open gaps: OAuth add flows, interactive key/label prompts, custom/plugin providers, OAuth-default
type selection, active-provider marking, source suppression and provider-specific warnings.

## Completion profile directory

Upstream: `hermes_cli/completion.py` at the pinned commit. Rust: `hermes completion
bash|zsh|fish` in `crates/cli/src/completion.rs`.

Ported: the generated bash/zsh/fish scripts complete profile names under
`<state-dir>/profiles` when `--state-dir` is given (or `$HOME/.hermes/profiles` otherwise),
embedding the directory as a shell-quoted literal so paths with spaces work; the parser walk,
top-level commands, subcommands, flags and profile-action completion remain unchanged.
Evidence: `completion_cli::{scripts_complete_profiles_under_the_selected_state_dir,
without_a_state_dir_the_home_default_is_used}`.

Open gaps: runtime switching when `--state-dir` differs from the generation-time value,
custom profile roots and shell-specific escaping beyond single quotes.

## Doctor fixes

Upstream: `hermes_cli/doctor_config.py::{_drift_stale_root_keys,_drift_max_iterations_ghost,
_drift_config_version}` at the pinned commit. Rust: `hermes doctor --fix` in
`crates/cli/src/doctor_cmd.rs`.

Ported: detects and repairs three local config drifts: stale root-level `provider`/`base_url`
keys are moved into the `model:` section when it is a mapping (comment-preserving edits), a stale
`HERMES_MAX_ITERATIONS` value in the `.env` file that disagrees with `agent.max_turns` is removed,
and an outdated `_config_version` runs the existing schema-filling migration. Without `--fix`
each drift is reported as an issue; fixed drifts print a success line and count toward the
summary. Evidence: `doctor_cli::{fix_migrates_stale_root_keys_and_the_env_ghost,
fix_leaves_current_configs_untouched,fix_and_ack_report_the_unported_paths}`.

Open gaps: seeding a missing config from the template/defaults, `.env` ghost repair for a scalar
`model`, deprecation sweeps, advisory acknowledgement and the full upstream fix report.

## Quick backup auth state

Upstream: `hermes_cli/backup.py::_QUICK_STATE_FILES` at the pinned commit. Rust:
`hermes backup --quick` in `crates/cli/src/backup_cmd.rs`.

Ported: the quick snapshot's critical-file set now includes `auth.json` alongside config.yaml,
.env, sessions.sqlite3 and cron/jobs.json, so pooled credentials survive the snapshot; the
manifest records its size and missing files are skipped. Evidence:
`backup_cli::quick_snapshot_copies_state_files`.

Open gaps: the wider upstream quick set (`state.db`, gateway/pairing JSONs, kanban/project
stores), WAL-safe SQLite snapshots, the full zip backup and restore.

## Journal mode header and sidecar checks

Upstream: `hermes_cli/sessions_cmd_journal_mode.py` at the pinned commit. Rust:
`hermes sessions set-journal-mode` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::set_journal_mode`.

Ported: before switching, the store must start with the `SQLite format 3\0` header and must not
have a non-empty `-wal`/`-shm`/`-journal` sidecar unless `--force`; a missing store is refused
and never created. The switch then verifies SQLite's reported mode. Evidence:
`sessions_journal::{switches_between_wal_and_delete,custom_store_and_missing_store_are_handled,
sidecars_and_non_sqlite_files_are_refused}`.

Open gaps: the full cross-process holder scan (live writers/locks), managed backends and header
variants from encrypted stores.

## Skills taps

Upstream: `hermes_cli/skills_hub.py::{do_tap,_tap_cli}` and `tools/skills_hub.py::TapsManager`
at the pinned commit. Rust: `hermes skills tap` in `crates/cli/src/skills_tap.rs`.

Ported: reads and atomically rewrites `skills/.hub/taps.json`; `list` prints repo/path rows (or
the default-source note), `add owner/repo [--path]` appends a tap and reports duplicates, and
`remove|rm <repo>` drops it and reports a missing tap. Evidence:
`skills_tap::{list_add_and_remove_taps,invalid_repos_and_stores_are_rejected}`.

Open gaps: hub browse/search/install/update/audit, trust/opt-in flags, snapshots, publishing and
the hub's cross-process lock file.

## Dump git provenance

Upstream: `hermes_cli/dump.py::{_version_line,_get_git_commit,_get_git_commit_date}` at the
pinned commit. Rust: `crates/cli/build.rs` stamps `HERMES_GIT_COMMIT`/`HERMES_GIT_COMMIT_DATE`,
rendered by `hermes dump` in `crates/cli/src/dump_cmd.rs`.

Ported: the version line reads `Hermes Agent v<version> [<short commit>] (<commit date>)` with
the running code's git identity, falling back to `[unknown]` when git is unavailable or the
build is not in a repository; the Rust OS/arch suffix is retained. Evidence:
`dump_cli::dump_reports_the_supported_setup_fields_without_secrets`.

Open gaps: tag-derived version numbers, dirty-tree markers, packaged builds without `.git` and
rebuild invalidation when HEAD moves.

## Dump shell-only key warning

Upstream: `hermes_cli/dump.py::_api_key_lines` at the pinned commit. Rust: `hermes dump` in
`crates/cli/src/dump_cmd.rs`.

Ported: a key resolved from the process environment but absent from the profile `.env` file is
annotated `(shell only — not in .env; managed/desktop backend may not see it)`, both under
`--show-keys` (after masking) and in the plain `set` form; `.env` keys stay unannotated and
credential-pool keys keep `set (auth pool)`. Evidence:
`dump_cli::shell_only_keys_are_flagged_but_dotenv_keys_are_not`.

Open gaps: managed `.env` layers, project `.env`, `${VAR}` references and platform/plugin
discovery.

## Logs home-directory routing

Upstream: `hermes_cli/logs.py` (update/handoff log names) at the pinned commit. Rust:
`hermes logs update|handoff` in `crates/cli/src/logs_cmd.rs`.

Ported: `update` and `handoff` resolve `update.log` and `desktop-update-handoff.log` under the
Hermes home (`<state-dir>/logs`) instead of a named profile's `logs/`, while agent/errors/
gateway/gui/desktop/mcp logs stay profile-scoped. Evidence:
`logs_cli::update_and_handoff_logs_read_the_home_directory`.

Open gaps: writing the logs, managed-home routing, global `--follow` across rotated files and
the remaining upstream log names.

## Config show API keys, timezone and platforms

Upstream: `hermes_cli/config_show.py::{show_config,_SHOW_CONFIG_API_KEYS,
_show_aux_overrides}` at the pinned commit. Rust: `hermes config show` in
`crates/cli/src/config_cmd.rs`.

Ported: prints a masked API-key section (OpenRouter, voice OpenAI, Exa, Parallel, Firecrawl,
Tavily, Perplexity, Browserbase, Browser Use, FAL, Anthropic), a Timezone section (`(server-local)`
when unset), an auxiliary Vision override row when provider/model differ from `auto`, and
Telegram/Discord configured state from the profile environment. Evidence:
`config_cli::show_reports_api_keys_timezone_messaging_and_aux_overrides`.

Open gaps: voice and skill-settings sections, the managed-scope banner, stale-env warnings and
the config/edit footer.

## Config show stale-env warning and footer

Upstream: `hermes_cli/config_show.py::_show_model_section` and `show_config` footer at the
pinned commit. Rust: `hermes config show` in `crates/cli/src/config_cmd.rs`.

Ported: when `agent.max_turns` and a `.env` `HERMES_MAX_ITERATIONS` disagree, the model section
prints `⚠ .env has stale HERMES_MAX_ITERATIONS=<value> (run 'hermes doctor --fix' to remove)`;
the output ends with the upstream edit/set/setup footer. Evidence:
`config_cli::show_warns_about_a_stale_max_iterations_ghost_and_prints_the_footer`.

Open gaps: the managed-scope banner, voice/skill sections and the remaining footer hints.

## Quick backup WAL-safe snapshot

Upstream: `hermes_cli/backup.py::{_snapshot_db,_zip_sqlite_snapshot}` at the pinned commit. Rust:
`hermes backup --quick` in `crates/cli/src/backup_cmd.rs`, backed by
`hermes_sqlite::snapshot_database`.

Ported: when a SQLite store has active `-wal`/`-shm`/`-journal` sidecars, the quick snapshot
uses `VACUUM INTO` to write a consistent self-contained copy instead of refusing the backup;
clean stores keep the fast file copy. Evidence:
`backup_cli::{quick_snapshot_snapshots_a_live_wal_store,quick_snapshot_copies_state_files,
an_invalid_store_with_a_sidecar_and_the_full_backup_fail}`.

Open gaps: the wider quick file set, the full zip backup, restore, and store-admin backup
semantics.

## Prune archived-session exclusion

Upstream: `hermes_cli/subcommands/sessions.py` prune `--include-archived` at the pinned commit.
Rust: `hermes sessions prune` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::list_sessions`.

Ported: prune now excludes already-archived sessions by default and deletes them only with
`--include-archived`; the listing query exposes the `archived` flag alongside pin and workspace
state. Evidence: `sessions_prune::archived_sessions_are_excluded_unless_requested`.

Open gaps: `--never-active`, message/token/cost filters, `--force` live-writer coordination and
routing/media cleanup.

## Prune never-active sessions

Upstream: `hermes_cli/subcommands/sessions.py` prune `--never-active` at the pinned commit. Rust:
`hermes sessions prune --never-active` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::delete_session_records`.

Ported: `--never-active` restricts candidates to sessions with zero messages and no title,
spares pinned/archived rows by default, previews under `--dry-run` and deletes through the row
deletion path (empty sessions cannot be opened as resumable). Evidence:
`sessions_prune::never_active_prunes_only_unused_sessions`.

Open gaps: the default 30-day age when omitted, keyed-gateway-only selection, token/tool-call
checks, `--force` writer coordination and routing/media cleanup.

## Hooks list mtime drift

Upstream: `hermes_cli/hooks.py::_cmd_list` at the pinned commit. Rust: `hermes hooks list` in
`crates/cli/src/hooks_cmd.rs`.

Ported: for an approved absolute-path hook, list compares the approval's
`script_mtime_at_approval` stamp with the current file mtime and prints
`⚠ script modified since approval (was ..., now ...) — run hermes hooks doctor to re-validate`.
Evidence: `hooks_cli::list_reports_mtime_drift_for_approved_scripts`.

Open gaps: interpreter-prefixed commands, outbound webhook targets and the colorized layout.

## Cron runs

Upstream: `hermes_cli/cron.py::cron_runs` and `cron/executions.py::list_executions` at the
pinned commit. Rust: `hermes cron runs` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::cron_run_history`.

Ported: merges durable `cron_claims` (status `claimed`, with the claim timestamp) and
`cron_outcomes` (`succeeded`/`failed`), sorts newest-first by occurrence, filters by exact job ID
and truncates to `--limit` (default 20); a missing store reports no attempts. Evidence:
`cron_runs::{lists_claims_and_outcomes_newest_first,missing_store_reports_no_attempts}`.

Open gaps: the upstream executions ledger (execution id, source, pid, running/cancelled states,
errors) and the scheduler's claim TTL recovery view.

## Skills project trust

Upstream: `hermes_cli/main_agent_cmds.py::_cmd_skills_trust` and
`agent/skill_utils.py::is_project_root_trusted` at the pinned commit. Rust:
`hermes skills trust|untrust` in `crates/cli/src/skills_trust.rs`.

Ported: resolves an explicit project root (canonicalized, must be a directory) or the nearest
ancestor holding `.git`, then appends/removes it from `skills.trusted_project_dirs` with
comment-preserving config edits; `trust` reports how many `SKILL.md` files the project's
`.hermes/skills`/`.agents/skills` trees hold, duplicates print `Already trusted`, and untrusting
an absent root prints `was not trusted`. Evidence:
`skills_trust::{trust_and_untrust_manage_the_config_list,
trust_defaults_to_the_enclosing_git_checkout}`.

Open gaps: runtime loading of trusted project skills, precedence over profile skills, symlink
resolution differences and the hub remainder.

## Hooks outbound webhook listing

Upstream: `agent/outbound_webhooks.py::iter_configured_targets` and
`hermes_cli/hooks.py::_cmd_list` at the pinned commit. Rust: `hermes hooks list` in
`crates/cli/src/hooks_cmd.rs`.

Ported: parses `hooks.outbound` entries into url, label (name or url), events, optional matcher,
timeout clamped to 1-60 seconds and signed state (`secret`/`secret_env` present); list prints a
separate outbound section and an empty store reports both kinds. Evidence:
`hooks_cli::list_reports_outbound_webhook_targets`.

Open gaps: event validation against the full hook set, delivery/signing/HMAC retries, safe-mode
gating and deduplication.

## Skills bundled-skill opt-out marker

Upstream: `hermes_cli/skills_hub.py::{do_opt_out,do_opt_in}` and
`tools/skills_sync_bundled_ops.py::set_bundled_skills_opt_out` at the pinned commit. Rust:
`hermes skills opt-out|opt-in` in `crates/cli/src/skills_opt.rs`.

Ported: `opt-out` writes `.no-bundled-skills` with the upstream explanation and leaves existing
skills untouched; `opt-in` removes it (or reports no marker) and notes that re-seeding is not
ported. `--remove`/`--sync` are accepted with an explicit not-ported note. Evidence:
`skills_opt::opt_out_writes_and_opt_in_removes_the_marker`.

Open gaps: pristine-bundled removal, bundled re-seeding, cache invalidation and confirmation.

## Insights

Upstream: `agent/insights.py::InsightsEngine` and `hermes_cli/main_agent_cmds.py::cmd_insights`
at the pinned commit. Rust: `hermes insights` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::insights_report`.

Ported: for the last N days (default 30, optional exact source filter), reports session/message
counts from session metadata, token totals and cost from `session_model_usage` (actual cost when
present, else estimated), per-model call/token/cost breakdowns, per-platform session counts and
the five top sessions by tokens; a missing store or no data prints the upstream empty message.
Evidence: `insights_cli::{reports_overview_models_platforms_and_top_sessions,
empty_or_missing_stores_report_no_data,days_filter_excludes_older_usage}`.

Open gaps: tool/skill pattern analysis, hourly/day activity charts, cost buckets, session
previews, pricing status labels and JSON output.

## Monitoring status

Upstream: `hermes_cli/main_agent_cmds.py::cmd_monitoring` (status) at the pinned commit. Rust:
`hermes monitoring status` in `crates/cli/src/monitoring_cmd.rs`.

Ported: reads `monitoring.gateway_health_export` (enabled, metrics/diagnostic/warning-error
switches, export and log intervals) and `monitoring.export.otlp` (enabled, endpoint), prints the
content-safety scope, and reports the OTel SDK as not installed because the exporter is not
ported. Evidence: `monitoring_cli::{defaults_report_disabled_export,
enabled_export_reports_intervals_and_endpoint,enabled_without_an_endpoint_is_called_out}`.

Open gaps: the live OTLP exporter, SDK availability detection, resource attributes and the
gateway health/diagnostic event emitters.

## Debug share local report

Upstream: `hermes_cli/debug.py::{collect_debug_report,_capture_dump}` at the pinned commit.
Rust: `hermes debug share --local` in `crates/cli/src/debug_cmd.rs`.

Ported: prints the setup dump followed by tails of agent/errors/gateway/gui/desktop/update/
handoff logs (`--lines`, default 200), redacting provider tokens and credential headers per line
unless `--no-redact`; missing logs are skipped. Uploading to paste.rs/Nous and paste deletion are
explicitly refused as unported. Evidence:
`debug_cli::{local_share_prints_the_dump_and_redacted_log_tails,
upload_and_delete_are_reported_as_unported,missing_logs_leave_only_the_dump}`.

Open gaps: paste/Nous uploads, URL credential redaction, sanitizer heal counters and paste
deletion.

## Auth status pool state

Upstream: `hermes_cli/auth_commands.py::auth_status_command` and
`_active_model_cooldowns` at the pinned commit. Rust: `hermes auth status` in
`crates/cli/src/auth_cmd.rs`.

Ported: each pool entry prints label, auth type, priority, `last_status`, the last error message/
reason/code and a `cooling down for N model(s)` line when `model_cooldowns` is non-empty; secret
tokens are never printed. Evidence: `auth_cli::status_reports_pool_exhaustion_and_cooldowns`.

Open gaps: live cooldown expiry times, OAuth provider rows, free-tier labeling and external-login
notices.

## Auth list pool exhaustion

Upstream: `hermes_cli/auth_commands.py::auth_list_command` at the pinned commit. Rust:
`hermes auth list` in `crates/cli/src/auth_cmd.rs`.

Ported: each provider row now appends `exhausted=N` when any pool entry has
`last_status: exhausted`, and prints the upstream reset hint when model cooldowns are active;
clean pools keep the plain `pool=N` summary. Evidence:
`auth_cli::list_reports_pool_exhaustion_and_reset_hints`.

Open gaps: per-entry rows, free-tier labels, external-login notices and live cooldown expiry.

## Sessions repair check

Upstream: `hermes_cli/sessions_cmd.py::_cmd_repair` at the pinned commit. Rust:
`hermes sessions repair --check-only` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::session_store_health`.

Ported: a missing store reports nothing to repair; an existing store is opened read-only, checked
with `PRAGMA integrity_check`, required `messages`/`session_metadata` tables are verified and a
sample row is read; a clean store prints `opens cleanly — no repair needed`, while a failing store
exits 1. A non-check-only run refuses the schema rebuild as unported. Evidence:
`sessions_repair::{healthy_store_passes_the_check,corrupt_store_and_missing_store_are_handled}`.

Open gaps: schema-drift detection, declarative repair, timestamped backups, recovery routing and
`--no-backup`.

## Profile alias wrappers

Upstream: `hermes_cli/profile_cmd.py::_profile_alias` and
`hermes_cli/profiles.py::{create_wrapper_script,remove_wrapper_script,check_alias_collision}` at
the pinned commit. Rust: `hermes profile alias` in `crates/cli/src/profile_alias.rs`.

Ported: creates or removes a `~/.local/bin/<alias>` POSIX wrapper that execs
`hermes -p <profile> "$@"` (custom `--name` points at the positional profile), validates alias
names, rejects collisions with non-Hermes commands or other profile names, and warns when the
wrapper directory is not on PATH. Evidence:
`profile_alias::{creates_custom_and_default_wrappers,
rejects_collisions_invalid_names_and_missing_profiles}`.

Open gaps: Windows `.bat` wrappers, `shutil.which` resolution parity and alias listing in
`profile list/show`.

## Profile info

Upstream: `hermes_cli/profile_cmd.py::_profile_info` and
`hermes_cli/profile_distribution.py::describe_distribution` at the pinned commit. Rust:
`hermes profile info` in `crates/cli/src/profile_info.rs`.

Ported: reads a profile's `distribution.yaml`, prints name/version plus description, author,
license, Hermes requirement, source and installed-at, and lists `env_requires` with required/
optional tags, descriptions and defaults; a plain profile reports it is not a distribution.
Evidence: `profile_info::{prints_distribution_metadata_and_env_requirements,
plain_profiles_and_errors_are_reported}`.

Open gaps: distribution install/update/export, manifest validation, distribution-owned path
tracking and managed identity.

## Status auth providers

Upstream: `hermes_cli/status_auth.py` and `hermes_cli/status.py` auth rows at the pinned commit.
Rust: `hermes status --full` in `crates/cli/src/status_cmd.rs`.

Ported: a `◆ Auth Providers` section lists `auth.json` providers and pool-only providers with
logged-in/stored state, an account/email/label when present and the credential-pool size; tokens
are never printed and an empty store reports `none stored`. Evidence:
`status_cli::full_status_reports_auth_providers_without_secrets`.

Open gaps: Nous/Codex/MiniMax/xAI OAuth rows, Anthropic token resolution, free-tier labels and
external-login notices.

## Doctor auth providers

Upstream: `hermes_cli/doctor.py::_check_auth_providers` at the pinned commit. Rust:
`hermes doctor` in `crates/cli/src/doctor_cmd.rs`.

Ported: lists stored `auth.json` providers and pool-only providers with logged-in/stored state and
pool size, never printing tokens; an empty store reports `no stored auth providers`. Evidence:
`doctor_cli::reports_auth_providers_without_secrets`.

Open gaps: Nous/Codex/MiniMax/xAI OAuth status rows, Anthropic token resolution and error hints.

## Config check toolset diagnostics

Upstream: `hermes_cli/config_check_diagnostics.py::config_check_diagnostics` at the pinned
commit. Rust: `hermes config check` in `crates/cli/src/config_cmd.rs`.

Ported: reports unknown names in `platform_toolsets.<platform>` lists and the top-level
`toolsets` list against the registry, treating `hermes-cli` as the bundled default alias; valid
configs print no diagnostics. Evidence: `config_cli::check_reports_unknown_toolsets`.

Open gaps: voice validation, disabled platform-plugin credential notices and per-version
diagnostics.

## Fallback check JSON

Upstream: `hermes_cli/fallback_check.py::cmd_fallback_check` at the pinned commit. Rust:
`hermes fallback check --json` in `crates/cli/src/fallback_cmd.rs`.

Ported: emits `{profile, live: false, ready, checked_at, results}` where each result carries
provider/model/base_url, `configured`, `auth_ready`, `inference_ready: null`, `ready` and
`status` (`ready`/`auth`/`config`); auth honors an inline `api_key`, then `key_env`/`api_key_env`,
then the provider profile's key variable. Exits 1 when any entry is not ready, including an empty
chain (ready true). `--live` is refused as unported. Evidence:
`fallback_cli::{json_check_reports_static_readiness,json_check_handles_an_empty_chain,check_honors_inline_api_keys_and_key_env}`.

Open gaps: live inference probes, model-returned evidence, latency and runtime provider
resolution.

## Cron cancel

Upstream: `hermes_cli/cron.py::cron_cancel` and `cron/cancellation.py::cancel_run` at the pinned
commit. Rust: `hermes cron cancel` in `crates/cli/src/main.rs`, backed by
`SqliteCronClaims::cancel`.

Ported: releases one job's durable claim and records a cancellation (occurrence, optional reason,
timestamp), printing the job and occurrence; a job with nothing in flight reports
`Nothing to cancel`. `cron runs` lists cancellations alongside claims/outcomes. Evidence:
`cron_runs::cancel_releases_the_claim_and_records_a_cancellation`.

Open gaps: interrupting a live process, execution ids/pids, cancel checks and the upstream
executions ledger.

## Cron notepad prompt injection

Upstream: `cron/notepad.py::render_notepad_section` and `cron/scheduler_prompt.py` at the pinned
commit. Rust: `notepad_prompt` in `crates/cli/src/cron_run.rs`.

Ported: before a claimed run, a non-empty notepad is rendered as the upstream
`## Job notepad (persistent across runs)` section with `- key: value` bullets and prepended to the
job prompt; an empty notepad leaves the prompt byte-identical. Evidence:
`cron_run::notepad_tests::prepends_non_empty_notepads_and_leaves_empty_ones_alone`.

Open gaps: profile-zone timestamps, notepad injection for gateway/scheduler runs and the
Python store's transaction wrapper.

## Cron natural weekday schedules

Upstream: `cron/jobs.py::{_natural_every_to_cron,_parse_clock_time}` at the pinned commit. Rust:
`hermes cron create`/`edit` in `crates/cli/src/cron_edit.rs`.

Ported: converts `every <day> [at] <time>` and bare `<day> at <time>` phrases into five-field
cron expressions: keyword days (day/daily/everyday, weekday(s), weekend(s)), comma/`and`-separated
weekday names, and clock forms (`9am`, `9:30pm`, `14:00`, bare 24h hour, noon/midday/midnight);
the original phrase is kept as the display string. Evidence:
`cron_create::natural_weekday_phrases_become_cron_schedules`.

Open gaps: six-field cron, locale-specific day names and croniter's full named-month/weekday
surface.

## Cron resume re-arm

Upstream: `cron/jobs.py::rearm_oneshot` and `hermes_cli/cron.py::cron_resume` at the pinned
commit. Rust: `hermes cron resume --at/--run-now` in `crates/cli/src/cron_edit.rs`.

Ported: re-arms a one-shot job by parsing the supplied timestamp/`in` form (or now), refreshing
schedule/display/next_run_at, enabling the job, clearing pause stamps and run/fire claims, and
resetting the repeat completed counter; recurring jobs, past one-shots and `--at`+`--run-now`
are refused. Evidence: `cron_edit::rearm_oneshot_jobs_with_at_and_run_now`.

Open gaps: live claim checks, timezone pinning and delivery re-arm side effects.

## Cron create paused reason

Upstream: `hermes_cli/subcommands/cron.py` (`--paused-reason`) and `cron/jobs.py::create_job` at
the pinned commit. Rust: `hermes cron create --paused-reason` in `crates/cli/src/cron_edit.rs`.

Ported: records a trimmed paused reason when the job is created paused, falling back to the
default `Created paused; awaiting operator approval.`; a reason without `--paused` is refused.
Evidence: `cron_create::paused_reason_is_recorded_and_requires_paused`.

Open gaps: reason validation length, paused delivery and live-run claims.

## Cron create timezone pin

Upstream: `hermes_cli/subcommands/cron.py` (`--timezone`) and `cron/jobs.py::create_job` at the
pinned commit. Rust: `hermes cron create --timezone` in `crates/cli/src/cron_edit.rs`.

Ported: validates the IANA zone, computes the cron schedule's first `next_run_at` in that wall
clock, stores `timezone` on the job and refuses a zone on non-cron schedules. Evidence:
`cron_create::timezone_pins_cron_schedules_and_is_validated`.

Open gaps: profile-zone inheritance edge cases, `grace_minutes` and catch-up/wrap knobs.

## Cron create schedule knobs

Upstream: `hermes_cli/subcommands/cron.py` and `cron/jobs_invariants.py::validate_schedule_knobs`
at the pinned commit. Rust: `hermes cron create` in `crates/cli/src/cron_edit.rs`.

Ported: `--grace-minutes` accepts 0-1440 and only on cron schedules, `--catch-up`/
`--no-catch-up` and `--wrap-response`/`--no-wrap-response` store boolean overrides, and conflicting
pairs are refused. Evidence:
`cron_create::grace_catch_up_and_wrap_knobs_are_stored_and_validated`.

Open gaps: profile inheritance and pruning of inherited knobs, plus delivery-side effects.

## Cron edit schedule knobs

Upstream: `cron/jobs.py::update_job` and `validate_schedule_knobs` at the pinned commit. Rust:
`hermes cron edit --timezone/--grace-minutes/--catch-up/--wrap-response` in
`crates/cli/src/cron_edit.rs`.

Ported: edits a cron job's pinned IANA timezone (recomputing `next_run_at` when the schedule is
unchanged and the job is not paused), validates `--grace-minutes` (0-1440, cron only), stores
catch-up/wrap overrides and refuses conflicting pairs and knobs on non-cron schedules. Evidence:
`cron_edit_job::schedule_knobs_are_edited_and_validated`.

Open gaps: inherited-knob pruning, live claims and delivery-side effects.

## Cron model pins

Upstream: `hermes_cli/subcommands/cron.py` (`--model`/`--provider`/`--base-url`) and
`cron/jobs.py::create_job/update_job` at the pinned commit. Rust: `hermes cron create|edit
--model/--provider/--base-url` in `crates/cli/src/cron_edit.rs`.

Ported: stores trimmed model/provider/base_url pins on create and edit without validating the
model; the job record then carries them for the runtime route. Evidence:
`cron_create::model_provider_and_base_url_pins_are_stored`,
`cron_edit_job::model_pins_are_edited`.

Open gaps: `--pin` main-model capture, capability validation and delivery-side routing.

## Cron main-model pin

Upstream: `cron/jobs_model_pin.py::_main_model_pin` and `_apply_pin_update` at the pinned commit.
Rust: `hermes cron create --pin` and `cron edit --pin/--unpin` in `crates/cli/src/cron_edit.rs`.

Ported: `--pin` locks the configured main `model.default`/`model.provider` onto the job when no
explicit `--model` is given, an explicit model wins, and `--unpin` clears both fields; conflicting
pin flags are refused and a missing main model errors. Evidence:
`cron_create::pin_locks_the_main_model_and_explicit_models_win`,
`cron_edit_job::pin_and_unpin_edit_model_fields`.

Open gaps: provider capability validation, delivery-side routing and the cronjob tool's pin
guards.

## Cron skills

Upstream: `hermes_cli/subcommands/cron.py` (`--skill`, `--add-skill`, `--remove-skill`,
`--clear-skills`) and `_apply_skill_fields` at the pinned commit. Rust: `hermes cron create
--skill` and `cron edit --skill/--add-skill/--remove-skill/--clear-skills` in
`crates/cli/src/cron_edit.rs`.

Ported: create normalizes/deduplicates repeated `--skill` names and stores `skills` plus the first
as `skill`; edit replaces, appends, removes or clears skills with clear > replace > add/remove
precedence and refreshes the first-skill field. Evidence:
`cron_create::skills_are_normalized_on_create`,
`cron_edit_job::skills_can_be_replaced_added_removed_and_cleared`.

Open gaps: skill execution in cron runs, script/monitor mode invariants and delivery.

## Cron script and no-agent mode

Upstream: `hermes_cli/subcommands/cron.py` (`--script`, `--no-agent`, `--agent`) and
`cron/jobs_invariants.py` at the pinned commit. Rust: `hermes cron create --script/--no-agent`
and `cron edit --script/--no-agent/--agent` in `crates/cli/src/cron_edit.rs`.

Ported: stores a trimmed script path/command, sets/clears `no_agent`, refuses no-agent mode
without a script (including after clearing the script) and rejects conflicting `--no-agent`/
`--agent`; an empty `--script` clears it. Evidence:
`cron_create::scripts_and_no_agent_mode_are_stored_and_validated`,
`cron_edit_job::scripts_and_no_agent_mode_are_edited`.

Open gaps: script execution/no-agent delivery, monitor scripts/URLs and mode invariants with
toolsets.

## Cron monitor, workdir and interpreter

Upstream: `hermes_cli/subcommands/cron.py` (`--monitor-script`, `--monitor-url`, `--workdir`,
`--interpreter`) and `cron/jobs_invariants.py` at the pinned commit. Rust: `hermes cron
create|edit` in `crates/cli/src/cron_edit.rs`.

Ported: stores a monitor script or URL (mutually exclusive, incompatible with no-agent), requires
an absolute `--workdir`, stores an interpreter path, and lets edit clear each field with an empty
value while validating the merged record. Evidence:
`cron_create::monitor_workdir_and_interpreter_are_stored_and_validated`,
`cron_edit_job::monitor_workdir_and_interpreter_are_edited`.

Open gaps: monitor hash suppression, workdir context injection, interpreter execution and
delivery.

## Cron continuity, failure delivery and reasoning

Upstream: `cron/job_args.py::_apply_continuity` and `hermes_cli/subcommands/cron.py` at the pinned
commit. Rust: `hermes cron create/edit --continuity/--no-continuity/--failure-deliver/
--reasoning-effort` in `crates/cli/src/cron_edit.rs`.

Ported: continuity adds/removes the `self` entry in `context_from` while preserving other refs
(create sets `["self"]`), failure delivery and reasoning effort store trimmed values and edit can
clear them with an empty value; conflicting continuity flags are refused. Evidence:
`cron_create::continuity_failure_delivery_and_reasoning_are_stored`,
`cron_edit_job::continuity_preserves_other_refs_and_clears_optional_fields`.

Open gaps: reasoning-effort capability validation/clamping, continuity prompt injection and
failure delivery.

## Cron incidents

Upstream: `hermes_cli/cron.py::cron_incidents` and `cron/incidents.py` at the pinned commit. Rust:
`hermes cron incidents` in `crates/cli/src/main.rs`, backed by
`crates/sqlite/src/cron_incidents.rs`.

Ported: a failed claim outcome creates a durable incident keyed by `(job_id, occurrence)` in
`detected`; `incidents [--state] [--json]` lists them newest-first and `incidents ack <id>` closes
one (`closed` + acked timestamp), reporting already-closed/missing ids. Evidence:
`cron_incidents::{failed_runs_create_and_ack_incidents,empty_store_reports_no_incidents}`.

Open gaps: normalized error signatures, `alerted`/`resolved` transitions, repeat-alert windows,
incident ids hashed from errors and outbound failure pings.

## Insights tool usage

Upstream: `agent/insights.py::_get_tool_usage` at the pinned commit. Rust: `hermes insights` in
`crates/cli/src/main.rs`, backed by `hermes_sqlite::insights_report`.

Ported: counts tool names from `assistant_tool_calls` payloads in sessions active within the
window (and optional source filter) and prints a `Tools` section sorted by call count. Evidence:
`insights_cli::reports_tool_usage_from_tool_call_messages`.

Open gaps: skill-specific breakdowns, tool success/failure status, hourly/day activity charts,
cost buckets and JSON output.

## Insights skill usage

Upstream: `agent/insights.py::_get_skill_usage` at the pinned commit. Rust: `hermes insights` in
`crates/cli/src/main.rs`, backed by `hermes_sqlite::insights_report`.

Ported: counts skill names from `skill_view`/`skill_manage` call arguments (`name` or `skill`) in
active sessions and prints a `Skills` section sorted by use count. Evidence:
`insights_cli::reports_tool_usage_from_tool_call_messages`.

Open gaps: skill-invocation text parsing, per-skill success/failure, hourly/day activity charts
and cost buckets.

## Insights daily activity

Upstream: `agent/insights.py` activity aggregation at the pinned commit. Rust: `hermes insights`
in `crates/cli/src/main.rs`, backed by `hermes_sqlite::insights_report`.

Ported: groups sessions by their metadata `started_at` date within the window/source filter and
prints an `Activity` section with `%b %d` labels and a 20-column bar. Evidence:
`insights_cli::reports_daily_activity`.

Open gaps: hourly buckets, message-level activity, weekday trends and cost buckets.

## Sessions export stdout

Upstream: `hermes_cli/subcommands/sessions.py` `--output -` at the pinned commit. Rust:
`hermes sessions export --output -` in `crates/cli/src/main.rs`.

Ported: `--output -` prints JSONL snapshots and every `--only user-prompts` view to stdout without
creating a file; the other single-session formats refuse stdout until a render-to-string path is
ported. Evidence: `sessions_export::jsonl_and_prompt_views_can_write_to_stdout`.

Open gaps: stdout for json/md/html single-session exports, trace/qmd formats and multi-session
filters.

## Sessions list zero limit

Upstream: `hermes_cli/subcommands/sessions.py` (`--limit 0` is `LIMIT 0`) at the pinned commit.
Rust: `hermes sessions list --limit 0` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::list_sessions`.

Ported: a zero limit is accepted and returns no rows (`No sessions found.`), while limits above
200 are refused; the query still probes one extra row only when a positive limit is requested.
Evidence: `sessions_list::zero_limit_returns_no_rows`.

Open gaps: preview text and message/token/cost filters.

## Logs home listing

Upstream: `hermes_cli/logs.py` list surface at the pinned commit. Rust: `hermes logs list` in
`crates/cli/src/logs_cmd.rs`.

Ported: for a named profile, the listing keeps the profile `logs/` section and adds a `Home logs`
section for the Hermes-home log directory (update/handoff logs), with sizes and ages; the default
profile lists one directory. Evidence: `logs_cli::list_includes_home_logs_for_named_profiles`.

Open gaps: a log writer, rotated-file handling and managed-home routing.

## Auth refresh/disconnect/upgrade paths

Upstream: `hermes_cli/auth_commands.py::{auth_refresh_command,auth_disconnect_command,
auth_upgrade_command}` at the pinned commit. Rust: `crates/cli/src/auth_cmd.rs` and
`crates/cli/src/main.rs`.

Ported: `auth refresh` resolves the pool target (1-based index/id/label, single-entry default),
reports non-OAuth entries and ambiguous pools, then refuses the actual refresh as unported;
`auth disconnect` points to `auth logout`, and `auth upgrade` reports the unported free-tier
upgrade. Evidence: `auth_cli::refresh_disconnect_and_upgrade_report_the_unported_paths`.

Open gaps: OAuth token refresh/rotation, remote grant revocation, Nous account upgrade and
plugin-dispatched auth handlers.

## Auth remove env-source cleanup

Upstream: `hermes_cli/auth_commands.py::auth_remove_command` and
`agent/credential_sources.py::find_removal_step` at the pinned commit. Rust: `hermes auth remove` in
`crates/cli/src/auth_cmd.rs`.

Ported: after removing a pool row whose `source` is `env`, the provider's registry `key_env` is
deleted from the profile `.env` (other keys untouched) and the removal is reported; manual rows
do not touch `.env`. Evidence:
`auth_cli::removing_an_env_sourced_credential_cleans_the_env_file`.

Open gaps: external OAuth/login-file cleanup, canonical alias suppression, custom-provider sources
and removal hints.

## Profile rename/delete wrapper aliases

Upstream: `hermes_cli/profiles.py::{rename_profile,delete_profile}` wrapper handling at the pinned
commit. Rust: `hermes profile rename|delete` in `crates/cli/src/main.rs`, backed by
`profile_alias::remove_for_profile`.

Ported: renaming a profile removes its default `~/.local/bin` wrapper and creates a new one for
the new name when a wrapper existed; deleting a profile removes its default wrapper. Evidence:
`profile_alias::rename_and_delete_follow_wrapper_aliases`.

Open gaps: session/routing identity migration, custom aliases on rename/delete and Windows
wrappers.

## Gateway run and status

Upstream: `hermes_cli/subcommands/gateway.py` and `hermes_cli/gateway.py` status paths at the
pinned commit. Rust: `hermes gateway run` and `gateway status` in `crates/cli/src/main.rs`,
backed by `hermes_gateway::api_server` and `crates/cli/src/gateway_status.rs`.

Ported: `gateway run` (and bare `gateway`) starts the foreground API server; `gateway status`
probes `API_SERVER_HOST:API_SERVER_PORT/health` with a 2-second timeout and reports running,
responding with a non-success status, or not running. Evidence:
`gateway_status::{reports_running_when_the_health_endpoint_answers,
reports_not_running_when_nothing_listens}`.

Open gaps: service install/start/stop/restart, pid/runtime-lock scans, multiplexer topology,
heartbeat/ticker health and platform adapters.

## Status gateway probe

Upstream: `hermes_cli/status.py` gateway rows at the pinned commit. Rust: `hermes status` in
`crates/cli/src/status_cmd.rs`, backed by `gateway_status::probe`.

Ported: the summary gateway row probes `API_SERVER_HOST:API_SERVER_PORT/health` (2-second
timeout) and reports running, responding with a non-success status, or not running. Evidence:
`gateway_status::status_summary_probes_the_gateway_health_endpoint`.

Open gaps: pid/runtime-lock scans, multiplexer topology, heartbeat freshness and ticker health.

## Dump gateway port state

Upstream: `hermes_cli/dump.py::_gateway_status` at the pinned commit. Rust: `hermes dump` in
`crates/cli/src/dump_cmd.rs`, backed by `gateway_status::probe_blocking`.

Ported: the features gateway row performs a 2-second blocking TCP connect to
`API_SERVER_HOST:API_SERVER_PORT` and reports `running (port open at host:port)` or `not running
at host:port`. Evidence: `gateway_status::dump_reports_gateway_port_state`.

Open gaps: pid/runtime-lock checks, health verification and platform/plugin discovery.

## Status deep store checks

Upstream: `hermes_cli/status.py` deep section at the pinned commit. Rust: `hermes status --deep` in
`crates/cli/src/status_cmd.rs`.

Ported: deep checks run `session_store_health` (clean open/integrity/tables) and parse the cron
store, reporting job counts; network probes remain marked unported. Evidence:
`status_cli::deep_marks_the_unported_probes`.

Open gaps: API connectivity probes, auth provider rows and package/version checks.

## CLI chat log writer

Upstream: `hermes_cli/logs.py` consumers and the agent log writer at the pinned commit. Rust:
`logs_cmd::append` called by `run_one_turn` in `crates/cli/src/main.rs`.

Ported: each CLI chat turn appends `YYYY-MM-DD HH:MM:SS <LEVEL> agent session=<id> ...` lines to
`logs/agent.log` for turn start, commit (response character count) and failure; log writes never
fail the turn. Evidence: `scripted_turn::chat_turns_append_agent_log_lines`.

Open gaps: gateway/cron writers, rotation/retention, structured JSON logs and log-level config.

## Cron run log writer

Upstream: cron scheduler log lines at the pinned commit. Rust: `logs_cmd::append` in
`crates/cli/src/cron_run.rs`.

Ported: explicit cron runs append `INFO cron session=<job> run started` and
`INFO/ERROR cron session=<job> run committed|failed` to `logs/agent.log`; log errors never fail the
run. Evidence: `cron_run::{cron_runs_write_agent_log_lines,failed_cron_runs_log_an_error}`.

Open gaps: gateway/scheduler tick logs, rotation/retention and structured log levels.

## Cron tick log writer

Upstream: cron scheduler log lines at the pinned commit. Rust: `logs_cmd::append` in
`crates/cli/src/cron_tick.rs`.

Ported: each scheduler-tick event line is appended as
`INFO cron session=tick <event>` to `logs/agent.log`; log errors never fail the tick. Evidence:
`cron_tick::due_interval_runs_advances_and_is_not_replayed`.

Open gaps: gateway log writer, rotation/retention and structured log levels.

## Gateway log writer

Upstream: gateway API log lines at the pinned commit. Rust: `hermes_gateway::logging::append`
called from `api_server` chat completions and runs create.

Ported: gateway chat-completion requests and `/v1/runs` creations append
`INFO gateway session=<id> ...` lines to `logs/gateway.log`; logging errors never fail the
request. Evidence: `gateway_runs::a_run_streams_its_events_and_settles_to_a_pollable_record`.

Open gaps: run lifecycle/error logging, rotation/retention, request bodies and structured levels.

## Config migration 38 → 39 (retired bfl toolset)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_39` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 39 (including unversioned files), `bfl` is removed from every
list under `platform_toolsets` and `known_builtin_toolsets`, preserving comments and the other
entries, with the upstream "Removed the retired BFL FLUX 3 toolset" notice. A config already at a
newer version is not rewritten by this step. Evidence:
`config_cli::migrate_strips_the_retired_bfl_toolset_from_old_configs`.

Open gaps: the rest of the per-version migration ladder (other retired keys, image/runtime
updates, plugin/SOUL migrations), migration retry semantics and interactive prompts.

## CLI command aliases

Upstream: argparse `aliases=` on the subcommands at the pinned commit. Rust: clap
`visible_alias`/`visible_aliases` on the `cron`, `hooks`, `mcp` and `fallback` subcommand enums in
`crates/cli/src/main.rs`.

Ported: `cron add`→create, `cron rm`/`delete`→remove, `cron history`→runs, `hooks ls`→list,
`hooks remove`/`rm`→revoke, `mcp ls`→list, `mcp rm`→remove and `fallback ls`→list, all shown in
help. Evidence: `command_aliases::{aliases_are_listed_in_help,
cron_add_delete_and_history_match_their_canonical_commands,
hooks_and_mcp_aliases_match_their_canonical_commands, fallback_ls_matches_the_list_command}`.

Open gaps: aliases whose canonical command is unported (connectors, plugins, secrets, webhook,
worktree, peer, moa, journey, gui, mcp config, fallback rm).

## Fallback chain normalization and removal

Upstream: `hermes_cli/fallback_cmd.py::{cmd_fallback_remove,_load_chain}` and
`hermes_cli/fallback_config.py::get_fallback_chain` at the pinned commit. Rust: `hermes fallback
remove` and the shared `chain` helper in `crates/cli/src/fallback_cmd.rs`.

Ported: the chain merges `fallback_providers` then legacy `fallback_model`, deduplicating by
provider/model/base_url and trimming provider/model/base URLs. `fallback remove` prints a numbered
menu (the curses menu's text fallback, also reachable as `rm`), takes Enter as the first entry,
treats the Cancel row, invalid input and EOF as a no-op, then writes the remaining entries to
`fallback_providers` and drops `fallback_model` while preserving other config blocks. `clear`
prints the chain, asks for confirmation (or takes `--yes`) and cancels on EOF/no. Evidence:
`fallback_cli::{remove_picks_an_entry_and_folds_the_legacy_chain,
remove_defaults_to_the_first_entry_and_reports_an_empty_chain,
remove_cancel_and_eof_leave_the_chain_untouched,clear_requires_confirmation_and_rm_is_an_alias}`.

Open gaps: provider-alias collapse during dedup, the curses picker, `fallback add`'s model picker,
live inference probes and the runtime fallback chain.

## Foreign session import

Upstream: `hermes_cli/foreign_sessions.py` and `hermes_cli/sessions_cmd.py::_cmd_import` at the
pinned commit. Rust: `hermes sessions import` in `crates/cli/src/sessions_import.rs`, writing
through `SqliteSession::append` and `hermes_sqlite::set_session_identity`.

Ported: Claude Code (`~/.claude/projects/*/*.jsonl`, `CLAUDE_CONFIG_DIR`) and Codex CLI
(`~/.codex/sessions`, recursive `rollout-*.jsonl`, `CODEX_HOME`) logs are discovered newest-first,
parsed into user/assistant text with `[ran tool: …]` markers, wrapper-tag and sidechain messages
skipped, consecutive same-role turns merged, and a leading assistant turn given a user stub. A
path infers its source (Codex wins), the numbered picker prints a non-interactive hint without a
terminal, and the chosen conversation lands as a `cli` session with its cwd and an
`Imported from <tool>: <first line>` title (unique-title collisions are ignored). Foreign files
are only read. Evidence: `sessions_import::{imports_a_claude_session_with_merged_turns,
imports_a_codex_session_and_stubs_a_leading_assistant_turn,
missing_inferable_and_empty_files_report_errors,
picker_lists_discovered_sessions_and_honors_env_roots}`.

Open gaps: gateway-mediated `session.mutate import`, desktop foreign-session browser, re-import
title dedupe, symlink containment and the foreign session id metadata column.

## Session prompt repair

Upstream: `hermes_cli/sessions_cmd.py::_cmd_repair_prompts` at the pinned commit. Rust: `hermes
sessions repair-prompts` in `crates/cli/src/sessions_repair_prompts.rs`, backed by
`hermes_sqlite::stored_prompts` and `clear_session_system_prompt`.

Ported: a scan reports stored prompts lacking the `skill_manage` guidance. Because the port does
not persist upstream's `tools[]` pin, every such row is reported as unverifiable and is never
changed by a scan, matching upstream's evidence requirement. An explicit session id resolves by
id/title/prefix and clears that row even when its prompt is healthy (`--apply`, with `--json`
skipping the confirmation); a session without a stored prompt reports nothing to clear. JSON
payloads carry `findings`, `unverifiable`, `apply` and `cleared`. Evidence:
`sessions_repair_prompts::{targeted_clear_removes_a_stored_prompt,
targeted_session_without_a_prompt_reports_nothing_to_clear, unknown_targets_exit_non_zero,
scan_reports_prompt_rows_without_pin_evidence_as_unverifiable}`.

Open gaps: persisted `tools[]` pins for evidence-based scan repair, the skill-safety heading
check, prompt-refresh epochs and gateway-mediated mutations.

## Skill bundles

Upstream: `hermes_cli/bundles.py` and `agent/skill_bundles.py` at the pinned commit. Rust:
`hermes bundles` in `crates/cli/src/bundles_cmd.rs`.

Ported: bundles are YAML files under `<profile>/skill-bundles` (or `HERMES_BUNDLES_DIR`) with a
name, one or more skills, an optional description and instruction. Names slugify like upstream
(`Clean Work` -> `/clean-work`), listing/show/delete resolve by slug, create writes atomically and
refuses an existing bundle without `--force`, malformed files are skipped, and a duplicate slug
keeps the first file alphabetically. Evidence: `bundles_cli::{creates_lists_shows_and_deletes_bundles,
invalid_bundles_are_refused_and_duplicate_slugs_collapse, bundles_directory_env_override_is_honored}`.

Open gaps: `/bundle` invocation and skill loading, gateway hot reload, interactive skill entry,
and bundle reload diffs within a running process.

## Clipboard image

Upstream: `hermes_cli/clipboard_cmd.py` and the Linux slice of `hermes_cli/clipboard.py` at the
pinned commit. Rust: `hermes clipboard image` in `crates/cli/src/clipboard_cmd.rs`.

Ported: with `WAYLAND_DISPLAY` set, `wl-paste --list-types` picks a preferred image MIME and
`wl-paste --type` extracts it; otherwise (or when Wayland has no image) X11 `xclip` reads
`TARGETS` and `image/png`. The bytes are staged beside `--out` and atomically renamed over it;
the reply carries the path, magic-byte MIME type and byte count. Exit codes match upstream (0
written, 1 no image, 3 no tool, 4 write failed) and `--json` prints one object. Evidence:
`clipboard_cli::{wayland_and_x11_images_are_written_atomically,
no_image_no_tool_and_write_failures_use_upstream_exit_codes}`.

Open gaps: macOS pngpaste/osascript, Windows and WSL PowerShell extraction, Finder file-url
copies, non-PNG normalization and clipboard text writes.

## Session listing preview and numeric filters

Upstream: `hermes_cli/sessions_cmd.py::_cmd_list` and the `--min-messages`/`--max-messages`,
`--min-tokens`/`--max-tokens`, `--min-cost`/`--max-cost`, `--min-tool-calls`/`--max-tool-calls`
flags at the pinned commit. Rust: `hermes sessions list` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::list_sessions_filtered`.

Ported: a session without a title shows its first active user message (payload or role/content
stores) truncated to 48 characters. Message-count bounds use the live message total; token bounds
use stored input+output counters; cost bounds use actual or estimated USD; tool-call bounds use
the stored counter, defaulting to zero when a column is absent. Evidence:
`sessions_list::preview_fills_missing_titles_and_numeric_filters_apply`.

Open gaps: end-reason, cwd, model/provider, user/chat/branch filters and lineage projection;
`--newer-than`/`--before`/`--after` are ported.

## Insights hourly activity

Upstream: `agent/insights.py::_compute_activity_patterns` and the `format_terminal` peak-hours
lines at the pinned commit. Rust: `hermes insights` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::insights_report`.

Ported: session start times feed a 24-hour histogram alongside the daily activity bars. The CLI
prints the five busiest hours as `9AM (12), …`, the number of active days, and the longest
consecutive-day streak when above one. Evidence: `insights_cli::reports_daily_activity`.

Open gaps: weekday breakdowns, estimated/included/unknown cost buckets, notable-session metrics
beyond tokens and JSON output.

## Log rotation

Upstream: `hermes_logging.py` rotation at the pinned commit (`logging.max_size_mb` /
`logging.backup_count`, stdlib `.1`/`.2` naming). Rust: `logs_cmd::append` and
`hermes_gateway::logging::append`.

Ported: before appending, the current file's size plus the new line is compared with
`logging.max_size_mb` (default 5); when it would exceed the limit, `.N` generations shift up,
the current file becomes `.1`, and a `backup_count` of 0 truncates the current file instead.
Missing or malformed config falls back to 5 MB / 3 backups. Evidence:
`logs_cmd::tests::{appends_rotate_when_the_size_limit_is_crossed,
zero_backups_truncate_the_current_log}` and `logging::tests::gateway_logs_rotate_at_the_configured_limit`.

Open gaps: age-based retention, concurrent-writer locking (upstream uses
ConcurrentRotatingFileHandler), compression and Windows-specific swaps.

## Approval allowlist suggestions

Upstream: `hermes_cli/approvals_suggest.py` at the pinned commit. Rust: `hermes approvals suggest`
in `crates/cli/src/approvals_suggest.rs`, backed by `hermes_sqlite::message_payloads_since`/
`message_payloads_from_db`.

Ported: stored `terminal` tool calls whose tool result lacks a block/denial marker are treated as
implied approvals. Hardline commands and unsafe dangerous classes are skipped; simple commands
derive a narrow glob (`git push --force origin main` -> `git push *`) that the runtime allowlist
matcher accepts, compound commands fall back to the class key. Patterns are aggregated, existing
`command_allowlist` entries excluded, and `--apply 1,3` merges selected patterns into config.yaml
atomically; `--json`, `--days`, `--min-count`, `--limit` and `--db` are supported. Evidence:
`approvals_suggest::{ranks_approved_dangerous_commands_and_excludes_blocked_or_unsafe_ones,
text_report_and_invalid_apply_are_handled, alternate_database_path_is_scanned}`.

Open gaps: resolved home-prefix folding, redaction-driven class fallback, concurrent config
locking and command allowlist aliases.

## Webhook subscription store

Upstream: `hermes_cli/webhook.py` at the pinned commit. Rust: `hermes webhook` in
`crates/cli/src/webhook_cmd.rs`.

Ported: every subcommand refuses unless `platforms.webhook.enabled`. `subscribe` validates the
route name, updates an existing route in place (keeping its secret/signature unless the profile
changes), generates a secret when omitted, refuses `--deliver-only` with `log` or together with
`--cron-job`, and stores description, events, prompt, skills, delivery target/chat ID, profile,
signature, mirror/script/cron fields and `created_at` in `webhook_subscriptions.json`, written
atomically with mode 0600. `list` prints the URL/profile/events/delivery/script, and `remove`
deletes a stored route. Evidence: `webhook_cli::{disabled_platform_reports_the_setup_hint,
subscribe_list_update_and_remove_routes, invalid_names_delivery_modes_and_profile_rebinds_are_refused}`.

Open gaps: gateway reception and HMAC verification, `test` POSTs, dispatchable-target and
route-profile existence checks, cron-job reference resolution, signature-specific headers and
concurrent mutation locking.

## Mixture-of-Agents presets

Upstream: `hermes_cli/moa_cmd.py` and `hermes_cli/moa_config.py::normalize_moa_config` at the
pinned commit. Rust: `hermes moa list|delete` in `crates/cli/src/moa_cmd.rs`.

Ported: named presets (or a legacy flat section, or built-in defaults) are listed with reference
models, reasoning effort, aggregator, the default/active preset and the provider-billing mismatch
note. Deleting a preset removes it, moves the default to the next preset, clears an active match,
refuses the only preset, and writes `moa.presets`/`default_preset`/`active_preset` atomically.
Evidence: `moa_cli::{lists_presets_with_default_active_and_mismatch_note,
deletes_presets_and_updates_default_and_active, defaults_and_legacy_flat_configs_are_listed}`.

Open gaps: the interactive `configure` picker, full preset normalization (temperature, timeout,
fan-out, degraded-reference policy, privacy filter), `/moa` runtime and JSON output.

## Global emergency stop

Upstream: `agent/estop.py` and `hermes_cli/subcommands/pause.py` at the pinned commit. Rust:
`hermes_config::estop` plus `hermes pause`/`hermes resume` in `crates/cli/src/main.rs`.

Ported: `pause` writes `<profile>/ESTOP` as JSON (`reason`, `engaged_at`), is idempotent, honors
an operator sentinel at the enclosing Hermes home, and reports still-paused with the reason.
`resume` removes every visible sentinel and reports resumed or not paused. A corrupt sentinel
still counts as engaged (fail safe). `cron run` and `cron tick` print the paused reply and skip
dispatch while engaged. Evidence: `estop::tests::{engage_state_reply_and_disengage,
corrupt_and_fleet_root_sentinels_still_pause}` and
`pause_cli::{pause_and_resume_manage_the_sentinel, fleet_root_sentinel_is_honored_and_removed,
cron_dispatch_is_held_while_paused}`.

Open gaps: gateway/CLI/TUI turn gating and paused reply, kanban dispatch, per-component
once-per-engagement logging and the `agent.estop.paused_reply` config string.

## Gateway emergency-stop gating

Upstream: `agent/estop.py::paused_reply` checked before new gateway turns at the pinned commit.
Rust: `hermes_config::estop::paused_reply` in the gateway `chat_completions` handler and
`/v1/runs` creation.

Ported: while any profile/fleet `ESTOP` sentinel exists, new chat completions return HTTP 503 with
`service_unavailable` and new runs return 503 with `paused`, both carrying the
`⏸️ Hermes is paused (reason)` notice. Removing the sentinel lets requests proceed again.
Evidence: `gateway_runs::paused_gateway_refuses_new_turns_and_runs`.

Open gaps: kanban dispatch, interactive CLI/TUI turn gating, the paused-reply config string and
per-component once-per-engagement logging.

## Skin management

Upstream: `hermes_cli/skin_cmd.py` and the built-in catalog in `hermes_cli/skin_engine.py` at the
pinned commit. Rust: `hermes skin list|use|set` in `crates/cli/src/skin_cmd.rs`.

Ported: nine built-in skin names/descriptions and user `skins/*.yaml` entries are listed with
source and the active marker (a user skin never shadows a built-in). `use` validates the name and
persists `display.skin`. `set` validates `#rrggbb`, edits an existing user skin in place, or forks
a built-in to `<name>-custom.yaml` carrying the changed color and activates the fork. Evidence:
`skin_cli::{lists_builtin_and_user_skins_and_switches,
set_forks_builtins_and_edits_user_skins_in_place}`.

Open gaps: full built-in palette forking, rendering/TUI/gateway live reload, spinner/branding/CSS
fields, light/dark palettes and skin file validation.

## Prompt size

Upstream: `hermes_cli/prompt_size.py::compute_prompt_breakdown` at the pinned commit. Rust:
`hermes prompt-size` in `crates/cli/src/prompt_size.rs`.

Ported: the profile prompt is assembled offline with `Tools::rebuilt_system_prompt`, the
`<available_skills>` block is measured separately, tool schemas are serialized and totaled, and
each schema is attributed to its toolset (largest-first). Human and `--json` output report
bytes/chars for the prompt, skills index and tool JSON, plus `--platform`. Evidence:
`prompt_size::{reports_prompt_and_tool_schema_bytes, platform_flag_is_echoed}`.

Open gaps: platform-specific toolsets beyond the CLI defaults, stable/context/volatile section
tiers, per-skill `SKILL.md` byte tables, memory/user-profile attribution, disabled-toolset
filtering and exact wire parity.

## Profile display names

Upstream: `hermes_cli/profiles.py::{rename_profile,set_profile_display_name,format_profile_label}` at
the pinned commit. Rust: `hermes profile rename` plus `Profiles::read_display_name`/
`set_display_name` in `crates/config/src/profiles.rs`.

Ported: `rename default <name>` no longer moves the installation root; it writes a
presentation-only `display_name` into `profile.yaml` and reports
`✓ Display name set: … (canonical id remains 'default')`. Named renames still move the directory
and wrapper. `profile list` renders `display_name (id)` when set, and `profile show` prints the
display name. Evidence: `profile_rename::{rename_moves_the_directory_and_keeps_the_active_marker,
rename_refuses_default_missing_and_existing_targets}` and
`profile_show::show_reports_supported_profile_fields_without_reading_secrets`.

Open gaps: session/routing identity migration, display names in gateway/Bot Mode surfaces,
`profile.yaml` metadata beyond description/display_name and service/wrapper teardown.

## Insights weekday activity

Upstream: `agent/insights.py::_compute_activity_patterns` weekday breakdown at the pinned commit.
Rust: `hermes insights` in `crates/cli/src/main.rs`, backed by `hermes_sqlite::insights_report`.

Ported: session start times also feed a Monday..Sunday histogram; the CLI prints the non-zero
weekdays as `Weekdays: Mon (3), Tue (1)` alongside peak hours, active days and the streak.
Evidence: `insights_cli::reports_daily_activity`.

Open gaps: estimated/included/unknown cost buckets, notable-session metrics beyond tokens and
JSON output.

## Status deep network probes

Upstream: `hermes_cli/status.py::_render_deep` at the pinned commit. Rust: `hermes status --deep`
in `crates/cli/src/status_cmd.rs`.

Ported: when an OpenRouter key is configured, a 10-second bearer request to
`https://openrouter.ai/api/v1/models` reports reachable or the HTTP/error status; without a key it
reports `no key configured`. A 1-second TCP connect to `127.0.0.1:18789` reports `in use` or
`available`. Evidence: `status_cli::deep_reports_store_and_network_probes`.

Open gaps: other provider reachability probes, pid/runtime-lock liveness, OAuth provider rows and
gateway slot usage.

## Config check version and edit seeding

Upstream: `hermes_cli/config.py::{_cmd_config_check,edit_config,seed_config_file}` at the pinned
commit. Rust: `hermes config check` and `config edit` in `crates/cli/src/config_cmd.rs`.

Ported: `config check` prints `Config version: N ✓` or `N → M (update available)` before the
optional-env/schema/toolset diagnostics. `config edit` creates a missing config.yaml from the
bundled defaults before opening `$EDITOR`/`$VISUAL` or the platform editor candidates.
Evidence: `config_cli::{check_lists_missing_optional_env_and_schema_keys,
edit_seeds_a_missing_config_file}`.

Open gaps: required-env grouping, deeper saved-config diagnostics, managed-scope refusal,
template-based seeding (`cli-config.yaml.example`) and editor exit-code policy.

## Session recovery inspection

Upstream: `hermes_cli/sessions_cmd.py::_cmd_recover` and `inspect_session_database` at the pinned
commit. Rust: `hermes sessions recover --inspect-only` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::inspect_session_database`.

Ported: the source must be a regular file; the store runs the read-only clean-open/integrity check
and reports `operation`, `source`, `recoverable`, `error` and row counts for canonical tables as
JSON (stdout or a new `--report` path, refusing overwrite). Incompatible flags (`--output` or
`--allow-partial` with `--inspect-only`) exit 2; a non-recoverable source exits 1. Evidence:
`sessions_recover::{inspect_reports_readable_canonical_tables,
corrupt_sources_and_unported_rebuilds_fail, incompatible_flags_are_refused}`.

Open gaps: chunked canonical rebuild into a separate output database, disposable source copies,
rowid-range salvage, recovery verdicts and active-database replacement policy.

## Skill-scaffolded title repair

Upstream: `hermes_cli/sessions_cmd.py::_cmd_retitle_skills` at the pinned commit. Rust: `hermes
sessions retitle-skills` in `crates/cli/src/sessions_retitle.rs`, backed by
`hermes_sqlite::skill_scaffolded_sessions`.

Ported: sessions whose user message is a `/skill` or bundle scaffold are scanned newest-first;
the typed instruction is recovered with the native scaffold parser, leading slash commands are
dropped, and the first line becomes a deterministic title (60 characters). Dry-run prints each
old → new pair; `--apply` writes through the session lease, trying `#2`, `#3`, … when the title is
taken. Sessions with plain text are ignored. Evidence:
`sessions_retitle::{dry_run_and_apply_retitle_skill_scaffolded_sessions, duplicate_titles_are_deduped,
plain_sessions_report_no_candidates}`.

Open gaps: upstream's auxiliary-model title generator, title lineage dedupe (`next_title_in_lineage`),
non-title response guards and JSON output.

## Search-index storage optimization

Upstream: `hermes_cli/sessions_cmd.py::_cmd_optimize_storage` at the pinned commit. Rust: `hermes
sessions optimize-storage` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::fts_storage_compact`.

Ported: a store with no expanded FTS tables reports
`Search index is already on the compact layout — nothing to do.` and exits 0; a missing store
exits 1, and an expanded FTS layout is refused until the rebuild is ported. `--no-vacuum`/`--yes`
are accepted for compatibility. Evidence:
`sessions_optimize_storage::{compact_layout_reports_nothing_to_do,
expanded_fts_layout_and_missing_store_are_reported}`.

Open gaps: expanded-FTS rebuild, progress reporting, disk preflight, VACUUM/`--no-vacuum`
semantics, writer pacing and size reporting.

## Prompt refresh requests

Upstream: `hermes_cli/sessions_cmd.py::_cmd_refresh_prompts` at the pinned commit. Rust: `hermes
refresh-prompts` in `crates/cli/src/refresh_prompts.rs`, backed by
`hermes_sqlite::clear_stored_prompts`.

Ported: a session target resolves by id/title/prefix and counts its stored prompt; otherwise every
stored prompt is counted. The prompts are cleared so the next turn rebuilds them from the current
SOUL.md, skills and context files, and the command prints the scope/count or a JSON
`{epoch, session_id, sessions}` reply. A missing target exits 1. Evidence:
`refresh_prompts::{refreshes_every_stored_prompt_and_reports_json,
one_session_refresh_and_text_scope}`.

Open gaps: upstream's restart-surviving refresh epoch, per-turn consumption, lineage-tip targeting
and gateway-mediated refresh.

## Doctor advisory acknowledgement

Upstream: `hermes_cli/doctor.py::_ack_advisory` and `security_advisories.py::ack_advisory` at the
pinned commit. Rust: `hermes doctor --ack <id>` in `crates/cli/src/doctor_cmd.rs`.

Ported: the known advisory catalog (currently `shai-hulud-2026-05`) is acknowledged into
`security.acked_advisories` as a list, idempotently; unknown IDs print the known set and exit 2.
Evidence: `doctor_cli::{ack_persists_advisory_and_unknown_ids_exit_two,
fix_is_local_and_unknown_advisories_exit_two}`.

Open gaps: compromised-package detection and startup banners, the remaining advisory catalog,
config seeding and OAuth/network probes.

## Gateway pid file and stop

Upstream: gateway runtime pid/lock handling at the pinned commit. Rust:
`hermes_config::gateway_pid`, written by `gateway run` and used by `gateway status`/`gateway stop`.

Ported: `gateway run` writes `<profile>/gateway.pid` (`pid`, `started_at`) before serving and
removes it when `serve` returns. `gateway status` reports `running (pid N)` when the pid is alive
and otherwise probes the configured `/health`. `gateway stop` sends SIGTERM, waits up to five
seconds (Linux treats zombies as dead), removes the pid file, and reports missing/stale files.
Evidence: `gateway_pid::tests::pid_file_round_trips_and_stale_pids_are_removed` and
`gateway_status::{stop_terminates_a_live_pid_file_gateway, stop_reports_a_missing_or_stale_pid_file}`.

Open gaps: service install/start/restart, runtime-lock scans, multiplexer topology and graceful
shutdown acknowledgement.

## Insights cost buckets

Upstream: `agent/insights.py::_cost_lines` cost buckets at the pinned commit. Rust: `hermes
insights` in `crates/cli/src/main.rs`, backed by `hermes_sqlite::insights_report`.

Ported: session `cost_status` values are counted into estimated, included (subscription — no
provider invoice) and unknown buckets. The overview prints the included and unknown counts when
non-zero next to the estimated cost. Evidence:
`insights_cli::reports_included_and_unknown_cost_buckets`.

Open gaps: actual-cost totals, per-model cost status, JSON output and notable-session metrics
beyond tokens.

## Gateway start and restart

Upstream: gateway lifecycle commands at the pinned commit. Rust: `hermes gateway start|restart` in
`crates/cli/src/gateway_status.rs`, on top of the pid-file gateway.

Ported: `gateway start` refuses a live pid, spawns the current binary as a detached
`gateway run` (state dir/profile preserved, stdout/stderr to `logs/gateway.stdout.log`) and waits
up to five seconds for a live pid file. `gateway restart` stops a running gateway then starts a
fresh one; both report the pid and log path. Evidence:
`gateway_status::start_spawns_a_detached_gateway_and_restart_replaces_it`.

Open gaps: service install/start/restart units, runtime-lock scans, multiplexer topology and
graceful shutdown acknowledgement.

## Session listing metadata filters

Upstream: `hermes_cli/sessions_cmd.py::_cmd_list` and `session_filters` at the pinned commit.
Rust: `hermes sessions list` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::list_sessions_filtered`.

Ported: `--newer-than`, `--before` and `--after` accept durations (`5h`, `2d`) or ISO/RFC3339
timestamps; `--end-reason`, `--cwd`, `--model`, `--provider`, `--branch` use equality or
case-insensitive substring matching, and `--user`, `--chat-id`, `--chat-type` use equality. Invalid
time filters are refused. Evidence: `sessions_list::metadata_filters_select_sessions`.

Open gaps: lineage projection, pagination beyond the limit probe, source-label provenance and
preview/token/cost filters beyond the stored counters.

## Session recovery rebuild

Upstream: `hermes_cli/sessions_cmd.py::_cmd_recover` and `recover_session_database` at the pinned
commit. Rust: `hermes sessions recover` in `crates/cli/src/main.rs`, backed by
`hermes_sqlite::{inspect_session_database,recover_session_database}`.

Ported: `--inspect-only` reports clean-open/integrity and canonical table counts. With `--output`,
the source and its sidecars are copied to a temporary directory, a fresh canonical schema is
initialized, and canonical tables are copied with column intersection; the active database is
never replaced, existing outputs/reports are refused, and the JSON report carries source, output
and copied row counts. Evidence: `sessions_recover::{inspect_reports_readable_canonical_tables,
corrupt_sources_and_unported_rebuilds_fail, incompatible_flags_are_refused}`.

Open gaps: chunked progress, rowid-range salvage (`--allow-partial`), `--work-dir`, FTS index
recreation, recovery verdicts and active-database replacement policy.

## Cron status liveness

Upstream: `hermes_cli/cron.py` status/gateway-liveness lines at the pinned commit. Rust: `hermes
cron status` in `crates/cli/src/cron_status.rs`.

Ported: after the due-run count, the command reports the emergency-stop reply when `ESTOP` is
engaged, `Gateway running (pid N)` when the gateway pid file is alive, or a
`Gateway not running; run hermes gateway start` hint. Evidence:
`cron_status::{empty_stores_report_no_active_jobs, reports_paused_state_and_gateway_liveness}`.

Open gaps: ticker heartbeat markers, runtime locks and external provider liveness.

## Cron list gateway warning

Upstream: `hermes_cli/cron.py::_warn_if_gateway_not_running` at the pinned commit. Rust: `hermes
cron list` in `crates/cli/src/cron_list.rs`.

Ported: after the job rows, an engaged `ESTOP` prints the paused reply; otherwise a live
`gateway.pid` suppresses the warning and a missing/dead pid prints
`No gateway appears to be running for profile '<name>'; start it with hermes gateway start`.
Evidence: `cron_list::warns_when_no_gateway_runs_and_reports_the_pause`.

Open gaps: runtime-lock and ticker-heartbeat liveness, shared multiplexer detection and the
service-install hints.

## Profile clone-all and clone-from

Upstream: `hermes_cli/profile_cmd.py::_profile_create` clone modes at the pinned commit. Rust:
`hermes profile create --clone-all|--clone-from` in `crates/cli/src/main.rs`, backed by
`Profiles::create_cloned_all`.

Ported: `--clone-from <name>` selects the source instead of the active profile and clones
config/.env/SOUL.md/skills. `--clone-all` copies the source's full tree except
`sessions.sqlite3*`, `cron`, `backups`, `state-snapshots`, `logs` and `sessions`, so plugins,
profile.yaml and other user files carry over. Evidence:
`profile_clone::{clone_all_copies_full_state_except_history_cron_and_snapshots,
clone_from_selects_another_profile}`.

Open gaps: `--no-skills`, channel/import sync, automatic aliases, credential mirroring and
gateway-mediated creation.

## Doctor config seeding

Upstream: `hermes_cli/doctor.py` config-file checks and `seed_config_file` at the pinned commit.
Rust: `hermes doctor` in `crates/cli/src/doctor_cmd.rs`.

Ported: a missing `config.yaml` is a finding; `doctor --fix` writes the bundled defaults before
the remaining checks, reporting `config.yaml seeded from bundled defaults`. Evidence:
`doctor_cli::missing_config_is_reported_and_fix_seeds_it`.

Open gaps: template-based seeding (`cli-config.yaml.example`), advisory detection/banners,
OAuth provider status and package/network probes.

## MCP stdio environment

Upstream: `hermes_cli/subcommands/mcp.py::--env` and the install path at the pinned commit. Rust:
`hermes mcp add --env` in `crates/cli/src/mcp_cmd.rs`.

Ported: repeated `--env KEY=VALUE` assignments become an `env` mapping on a stdio
`mcp_servers.<name>` entry; malformed assignments, empty keys, and `--env` with `--url` are
refused. Evidence: `mcp_add_remove::stdio_env_assignments_are_written_and_malformed_ones_refused`.

Open gaps: connection probes, discovery/auth, presets, catalog installs and env expansion.

## MCP auth and connect timeout

Upstream: `hermes_cli/subcommands/mcp.py::{--auth,--connect-timeout}` at the pinned commit. Rust:
`hermes mcp add` in `crates/cli/src/mcp_cmd.rs`.

Ported: `--auth oauth|header` and a positive `--connect-timeout` are written onto URL or stdio
entries; zero/negative timeouts are refused. Evidence:
`mcp_add_remove::auth_and_connect_timeout_are_written`.

Open gaps: connection probes, tool discovery/selection, OAuth flows, presets, catalog installs
and header values.

## Config scalar list slots

Upstream: `hermes_cli/config.py::_SCALAR_AS_ONE_ITEM_LIST_KEYS` at the pinned commit. Rust:
`hermes config set` in `crates/cli/src/config_cmd.rs`.

Ported: a scalar assigned to `agent.disabled_toolsets` or `skills.disabled` is wrapped as a
one-item list before the shape guard, while other list slots still refuse a string. Evidence:
`config_cli::scalar_values_wrap_for_the_list_slots`.

Open gaps: other scalar-to-list slots, managed-scope pins and `${VAR}` expansion.

## Profile show metadata

Upstream: `hermes_cli/profile_cmd.py::_profile_show` at the pinned commit. Rust: `hermes profile
show` in `crates/cli/src/main.rs`, with `profile_alias::alias_for_profile`.

Ported: the report includes display name, model with provider, gateway pid status, profile skill
count, `distribution.yaml` name@version/source, the wrapper alias, description, `.env` and
`SOUL.md` presence. Evidence:
`profile_show::show_reports_provider_skills_distribution_and_alias`.

Open gaps: gateway supervision/multiplexer status, distribution install/update and alias
enumeration beyond the first matching wrapper.

## Profile list table

Upstream: `hermes_cli/profile_cmd.py::_profile_list` at the pinned commit. Rust: `hermes profile
list` in `crates/cli/src/main.rs`.

Ported: a Profile/Model/Gateway/Alias/Distribution table with display names and the active `◆`
marker; gateway is the pid-file liveness, alias is the matching wrapper, and distribution is
`name@version` from `distribution.yaml`. Evidence:
`profile_list::{list_reports_each_profile_model, list_marks_a_missing_model,
list_reports_gateway_alias_and_distribution_columns}`.

Open gaps: gateway supervision/multiplexer status, unfinished-delete rows and shared-credential
warnings.

## Profile create description and skill opt-out

Upstream: `hermes_cli/profile_cmd.py::_profile_create` flags at the pinned commit. Rust: `hermes
profile create --description|--no-skills` in `crates/cli/src/main.rs`.

Ported: `--description` writes the user-authored `profile.yaml` description, and `--no-skills`
writes the `.no-bundled-skills` opt-out marker and reports it. Evidence:
`profile_clone::create_description_and_no_skills_flags_are_written`.

Open gaps: channel cloning, import sync, credential mirroring, automatic aliases and bundled-skill
seeding.

## Login deprecation and logout

Upstream: `hermes_cli/auth.py::{login_command,logout_command}` at the pinned commit. Rust:
`hermes login`/`hermes logout` in `crates/cli/src/main.rs`, backed by `auth_cmd::logout`.

Ported: `login` accepts the legacy flags and prints the auth/model/setup redirect. `logout`
clears a named provider or the active/config provider's stored auth state, reporting
`No auth state found for <provider>` when nothing is stored and `No provider is currently logged
in` when no provider is selected. Evidence: `login_logout::{login_is_a_deprecation_notice,
logout_clears_the_named_or_active_provider}`.

Open gaps: OAuth token revocation, config-provider reset, cross-profile Nous cleanup and the
known-provider allowlist.

## Config-enabled platform discovery

Upstream: status/dump platform discovery at the pinned commit. Rust: `status` and `dump` in
`crates/cli/src/{status_cmd,dump_cmd}.rs`, with `dump_cmd::config_platforms`.

Ported: platform names come from credential env vars and from `platforms.<name>.enabled: true`
in config.yaml, deduplicated and sorted; disabled platforms are omitted. Evidence:
`status_cli::config_enabled_platforms_are_reported` and
`dump_cli::dump_reports_config_enabled_platforms`.

Open gaps: plugin discovery, gateway-connected platform labels and platform capability probes.

## Dump enabled plugins

Upstream: dump plugin discovery at the pinned commit. Rust: `hermes dump` in
`crates/cli/src/dump_cmd.rs`, with `config_plugins`.

Ported: `plugins.enabled` names are trimmed, sorted, deduplicated and printed as
`plugins: <names>` (or `none`). Evidence: `dump_cli::dump_reports_enabled_plugins`.

Open gaps: manifest-based installed/bundled plugin discovery, plugin versions and source
annotations.

## Claude Code trace export

Upstream: `agent/trace_upload.py::build_trace_jsonl` and `sessions export --format trace` at the
pinned commit. Rust: `hermes sessions export --format trace` in `crates/cli/src/main.rs`, backed
by `crates/cli/src/trace_export.rs`.

Ported: one JSONL line per non-system message with `parentUuid` chaining, `uuid`, `sessionId`,
`cwd`, timestamp, Claude Code `type`, user/assistant/tool-result/tool-use blocks and redacted text
and tool inputs by default. `--output -` writes to stdout; `--only` is refused for trace. Evidence:
`sessions_export_trace::trace_export_emits_claude_code_jsonl_with_redaction`.

Open gaps: Hugging Face upload, `--no-redact` opt-out, git branch detection and multi-session
trace directories.

## Session store repair

Upstream: `hermes_cli/sessions_cmd.py::_cmd_repair` at the pinned commit. Rust: `hermes sessions
repair` in `crates/cli/src/main.rs`, backed by `session_store_health`,
`initialize_session_store` and `recover_session_database`.

Ported: a damaged store is backed up (`sessions.sqlite3.bak-<timestamp>` plus sidecars unless
`--no-backup`), missing schema tables are initialized in place, and if the store still fails the
canonical tables are rebuilt into `sessions.sqlite3.repaired` and renamed over the active store
after sidecar cleanup. Corrupt stores preserve the backup and exit 1; `--check-only` refuses
without changes. Evidence: `sessions_repair::{repair_initializes_missing_schema_and_takes_a_backup,
check_only_refuses_and_no_backup_skips_the_copy, corrupt_stores_keep_the_backup_and_fail}`.

Open gaps: rowid-range salvage, FTS index recreation, multi-strategy repair and live-writer
coordination.

## Config check saved-configuration diagnostics

Upstream: `hermes_cli/config.py::_cmd_config_check` and `config_check_diagnostics` at the pinned
commit. Rust: `hermes config check` in `crates/cli/src/config_cmd.rs`.

Ported: besides the version/optional-env/schema/toolset checks, the diagnostics section reports
stale root-level `provider`/`base_url` keys and a `HERMES_MAX_ITERATIONS` env ghost, both pointing
at `hermes doctor --fix`. Evidence: `config_cli::check_reports_stale_root_keys_and_the_env_ghost`.

Open gaps: deeper saved-config diagnostics (managed scope, `${VAR}` references, retired keys and
platform-plugin checks).

## Doctor external tools

Upstream: `hermes_cli/doctor_platform.py::_check_git_and_rg` at the pinned commit. Rust: `hermes
doctor` in `crates/cli/src/doctor_cmd.rs`.

Ported: `git --version`, `rg --version` and `node --version` are probed and reported as found
versions or `not found` (informational, not a failing finding). Evidence:
`doctor_cli::reports_external_tool_versions`.

Open gaps: package/npm audit, browser/node install checks, network connectivity and advisories.

## QMD/Markdown export

Upstream: `hermes_cli/session_export_md.py::render_session_markdown` at the pinned commit. Rust:
`hermes sessions export --format qmd` in `crates/cli/src/main.rs`, backed by
`crates/cli/src/qmd_export.rs`.

Ported: one session renders as YAML frontmatter (id/title/source/timestamps/model/provider/cwd/
archived/counts/format/exporter), a titled transcript with message headings and tool-call JSON,
and an export-verification section whose SHA256 covers the body with the digest line set to
`pending`. `--redact` masks message bodies and tool arguments. Evidence:
`sessions_export_qmd::qmd_export_writes_frontmatter_and_a_verifiable_digest`.

Open gaps: directory exports, manifests, force/delete-after-verified, lineage segments and
multi-session exports.

## Profile use output

Upstream: `hermes_cli/profile_cmd.py::_profile_use` at the pinned commit. Rust: `hermes profile
use` in `crates/cli/src/main.rs`.

Ported: switches the active profile marker and prints `Switched to: <name>`. Evidence:
`profile_list::use_reports_the_switched_profile`.

Open gaps: gateway routing/multiplexer activation and default-profile display.

## Auth logout active-provider cleanup

Upstream: `hermes_cli/auth.py::logout_command` at the pinned commit. Rust: `hermes auth logout` in
`crates/cli/src/auth_cmd.rs`.

Ported: removing a provider's stored auth also clears `active_provider` when it names that
provider. Evidence: `auth_cli::remove_and_logout_edit_the_store`.

Open gaps: OAuth token revocation, `--sub` logout, config-provider reset and plugin routing.

## Auth logout config-provider reset

Upstream: `hermes_cli/auth.py::{logout_command,_reset_config_provider}` at the pinned commit. Rust:
`hermes auth logout` in `crates/cli/src/auth_cmd.rs`.

Ported: when config `model.provider` matches the logged-out provider, it is reset to `auto` and a
present `model.base_url` to the OpenRouter endpoint, with the upstream follow-up line depending on
`OPENROUTER_API_KEY`. A non-matching config reports `Model provider configuration was unchanged`.
Evidence: `auth_cli::logout_resets_a_matching_config_provider`.

Open gaps: OAuth token revocation, `--sub` logout, plugin routing and known-provider validation.

## Doctor retired-model check

Upstream: `hermes_cli/model_retirement.py` and `doctor_config.py::_check_retired_primary_model` at
the pinned commit. Rust: `hermes doctor` in `crates/cli/src/doctor_cmd.rs`.

Ported: the configured primary (`model.provider` + `model.default`, stripping the `-900k` suffix)
is matched against the retired Codex models (`gpt-5.5`, `gpt-5.3-codex-spark`, `gpt-5.4`,
`gpt-5.4-mini`) and reported as a failing finding with the retirement date, scope, suggested
replacement and documentation URL; healthy models report the ok line. Evidence:
`doctor_cli::retired_codex_models_are_reported`.

Open gaps: xAI retirement, session-reset retirement, retired auxiliary models and startup banners.

## Doctor xAI retirement check

Upstream: `hermes_cli/xai_retirement.py` and `doctor_config.py::_check_xai_retirement` at the
pinned commit. Rust: `hermes doctor` in `crates/cli/src/doctor_cmd.rs`.

Ported: `principal.model`, every `auxiliary.<slot>.model`, `delegation.model`, `tts.xai.model` and
`plugins.image_gen.xai.model` are scanned for the May 15, 2026 retired Grok models (provider
prefixes `x-ai/`/`xai/` stripped), reported as failing findings with replacements and the
migration-guide URL; healthy configs report the ok line. Evidence:
`doctor_cli::retired_xai_model_references_are_reported`.

Open gaps: applying the xAI migration, session-reset retirement and startup banners.

## Doctor session-reset retirement

Upstream: `hermes_cli/session_reset_retirement.py` and
`doctor_config.py::_check_retired_session_reset` at the pinned commit. Rust: `hermes doctor` in
`crates/cli/src/doctor_cmd.rs`.

Ported: top-level and `gateway.session_reset` blocks with `mode: idle|daily|both` are reported as
failing findings with the plugin install hint and the move-to-top-level hint for the gateway form;
healthy configs report the ok line. Evidence:
`doctor_cli::retired_session_reset_policies_are_reported`.

Open gaps: plugin-enabled detection, applying the migration and startup banners.

## Doctor directory structure

Upstream: `hermes_cli/doctor_state.py::_check_directory_structure` at the pinned commit. Rust:
`hermes doctor` in `crates/cli/src/doctor_cmd.rs`.

Ported: the profile root and `cron/`, `sessions/`, `logs/`, `skills/` (and `memories/` when
memory is enabled) are checked; `--fix` creates missing dirs. SOUL.md is reported as configured,
empty or missing, and `--fix` writes a basic persona template. Evidence:
`doctor_cli::directory_structure_is_reported_and_fixed`.

Open gaps: scratch dirs, legacy desktop checkout detection, memory-file migration and
directory permission policy.

## Doctor gateway state

Upstream: gateway supervision checks at the pinned commit. Rust: `hermes doctor` in
`crates/cli/src/doctor_cmd.rs`.

Ported: the Gateway section reports the emergency-stop reply, `gateway running (pid N)` when the
pid file is alive, or a `gateway not running` hint. Evidence:
`doctor_cli::reports_gateway_liveness_and_pause_state`.

Open gaps: systemd/launchd service supervision, multiplexer ownership and heartbeat checks.

## Config migration 32 → 33 (delegation async children)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_33` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 33, `delegation.max_async_children` is removed; when it is a
positive number above the default 3 and above the current `max_concurrent_children`, that value is
folded into `max_concurrent_children` first. Evidence:
`config_cli::migrate_folds_deprecated_max_async_children`.

Open gaps: the rest of the migration ladder, personality reset, Relay plugin removal and
per-version retry semantics.

## Config migration 37 → 38 (legacy Relay plugin)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_38` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 38, `nemo_relay` and `observability/nemo_relay` are removed from
`plugins.enabled` while other entries are kept, with the upstream warning naming the removed
plugins and the Relay plugins.toml/env override. Evidence:
`config_cli::migrate_removes_legacy_relay_plugins`.

Open gaps: the rest of the migration ladder, personality reset and per-version retry semantics.

## Config migrations 45 → 46 and 49 → 50

Upstream: `hermes_cli/config_migrations.py::{_migrate_to_46,_migrate_to_50}` at the pinned commit.
Rust: `hermes config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 46, an MCP server's truthy editor `disabled` becomes
`enabled: false` and the inert key is dropped (falsy `disabled` is left as-is); for configs below
version 50, `security.tirith_enabled/path/timeout/fail_open` are removed while other security keys
stay. Evidence: `config_cli::migrate_carries_mcp_disabled_and_drops_tirith_keys`.

Open gaps: the rest of the migration ladder (personality reset, sandbox/Vercel defaults, curator
windows, prompt-cache template, left-core plugins, MoA advisor) and per-version retries.

## Config migration 55 → 56 (retired MoA Codex advisor)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_56` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 56, every named MoA preset and the legacy flat
`moa.reference_models` mapping has an `openai-codex` slot on `gpt-5.5` rewritten to `gpt-6.1-sol`;
other slots and aggregators are preserved. Evidence:
`config_cli::migrate_moves_the_retired_moa_codex_advisor`.

Open gaps: the rest of the migration ladder and per-version retry semantics.

## Config migrations 44 → 45 and 48 → 49

Upstream: `hermes_cli/config_migrations.py::{_migrate_to_44,_migrate_to_49}` at the pinned commit.
Rust: `hermes config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 45, curator `stale_after_days` 30 and `archive_after_days` 90
are rewritten to 14/30 while explicit values stay; for configs below version 49, a saved
`terminal.vercel_runtime: node24` and its matching `.env` `TERMINAL_VERCEL_RUNTIME` are dropped so
the managed image default applies, while a chosen runtime (node22) stays. Evidence:
`config_cli::migrate_updates_curator_defaults_and_drops_the_old_vercel_runtime`.

Open gaps: the rest of the migration ladder (personality reset, connections toolset, sandbox
images, prompt-cache template, left-core plugins) and per-version retry semantics.

## Config migration 44 → 45 (Connections toolset and curator defaults)

Upstream: `hermes_cli/config_migrations.py::{_migrate_to_45,_migrate_to_44}` at the pinned commit.
Rust: `hermes config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 45, explicit non-empty `platform_toolsets` lists gain
`connections` (sorted) unless the platform's `known_builtin_toolsets` already names it or
`agent.disabled_toolsets` disables it globally; curator `stale_after_days` 30 and
`archive_after_days` 90 are rewritten to 14/30 while explicit values stay. Evidence:
`config_cli::{migrate_enables_the_connections_toolset,
migrate_updates_curator_defaults_and_drops_the_old_vercel_runtime}`.

Open gaps: composite toolset detection, plugin toolset keys and the rest of the migration ladder.

## Config migration 47 → 48 (sandbox image defaults)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_48` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 48, `terminal.docker_image`, `modal_image`, `daytona_image`
and `singularity_image` values equal to the legacy plain sandbox images are unset so the
desktop-stack default applies; custom pins are preserved. Evidence:
`config_cli::migrate_drops_legacy_sandbox_image_defaults`.

Open gaps: the rest of the migration ladder and per-version retry semantics.

## Config migration 53 → 54 (prompt-cache template TTL)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_54` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 54, `prompt_caching.cache_ttl: "5m"` is removed only when its
line still carries the installer template comment (`# use "1h" for long sessions with pauses
between turns`); a bare `5m` is kept with an informational notice. Evidence:
`config_cli::migrate_drops_the_template_seeded_prompt_cache_ttl`.

Open gaps: the rest of the migration ladder and per-version retry semantics.

## Config migration 12 → 13 (dead model env keys)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_13` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 13, `LLM_MODEL` and `OPENAI_MODEL` are removed from the profile
`.env` while other keys stay. Evidence: `config_cli::migrate_clears_dead_model_env_keys`.

Open gaps: the rest of the migration ladder and per-version retry semantics.

## Config migration 15 → 16 (tool-progress overrides)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_16` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 16, `display.tool_progress_overrides` entries move to
`display.platforms.<platform>.tool_progress` unless the platform already has a value; the legacy
key is removed. Evidence: `config_cli::migrate_moves_tool_progress_overrides_into_platforms`.

Open gaps: the rest of the migration ladder and per-version retry semantics.

## Config migration 16 → 17 (compression summary keys)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_17` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 17, non-empty `compression.summary_model`, `summary_provider`
(skipping `auto`) and `summary_base_url` move to `auxiliary.compression` unless the target slot has
an explicit value; the legacy keys are removed. Evidence:
`config_cli::migrate_moves_compression_summary_keys_to_auxiliary`.

Open gaps: the rest of the migration ladder and per-version retry semantics.

## Config migration 28 → 29 (write_mode → write_approval)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_29` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 29, `memory.write_mode` and `skills.write_mode` become boolean
`write_approval` (`approve` → true, anything else → false) and the legacy key is removed.
Evidence: `config_cli::migrate_renames_write_mode_to_write_approval`.

Open gaps: the rest of the migration ladder and per-version retry semantics.

## Config migration 33 → 34 (personality reset)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_34` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 34, a saved `display.personality` name is reset to an empty
string with the upstream notice; an unrelated `agent.system_prompt` is preserved. Evidence:
`config_cli::migrate_resets_the_saved_personality`.

Open gaps: scrubbing `agent.system_prompt` when it verbatim matches a rendered personality (needs
the personality catalog) and the rest of the migration ladder.

## Dump installed plugin manifests

Upstream: plugin discovery at the pinned commit. Rust: `hermes dump` in
`crates/cli/src/dump_cmd.rs`, with `config_plugins`.

Ported: `plugins.enabled` names plus directories under `<profile>/plugins` carrying a
`plugin.yaml`/`plugin.yml` manifest (name from the manifest or directory) are merged, sorted and
deduplicated into the `plugins:` line. Evidence:
`dump_cli::dump_discovers_installed_plugin_manifests`.

Open gaps: plugin versions/source annotations, bundled plugin discovery and catalog provenance.

## Doctor MCP server security

Upstream: `hermes_cli/mcp_security.py::validate_mcp_server_entry` and
`doctor_config.py::_check_mcp_security` at the pinned commit. Rust: `hermes doctor` in
`crates/cli/src/dashboard/doctor_cmd.rs` (actually `crates/cli/src/doctor_cmd.rs`).

Ported: each `mcp_servers` entry is checked for known IOC substrings, a shell interpreter with an
inline `-c`/`-Command` script, OS persistence paths (`authorized_keys`, `.ssh/`, `/etc/sudoers`,
cron/systemd/rc/shell-rc) and egress tools (`curl`, `wget`, `nc`, `socat`, `/dev/tcp/`), reported
as failing findings; safe entries report an ok line. Evidence:
`doctor_cli::mcp_server_security_checks_flag_suspicious_entries`.

Open gaps: wrapper peeling (`env`/`sudo`/`timeout`), exfil-hint correlation, structured argument
redaction and save/spawn-time enforcement.

## Doctor toolset availability

Upstream: `doctor.py::_check_tool_availability` at the pinned commit. Rust: `hermes doctor` in
`crates/cli/src/doctor_cmd.rs`.

Ported: `platform_toolsets.<platform>` lists and the root `toolsets` list are checked against the
native registry plus `hermes-cli`/`hermes`/`connections`; unknown names are failing findings, and
all-known selections report an ok line. Evidence: `doctor_cli::reports_unknown_toolsets`.

Open gaps: plugin-provided toolsets, platform-specific toolset capability checks and tool schema
probes.

## Config migration 22 → 23 (curator directory)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_23` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 23, `logs/curator/` is created for curator runs; the curator and
`auxiliary.curator` default keys are supplied by the existing schema filling. Evidence:
`config_cli::migrate_creates_the_curator_logs_directory`.

Open gaps: explicit per-key seed reporting and the rest of the migration ladder.

## Config migration 20 → 21 (plugin opt-in grandfathering)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_21` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: when `plugins.enabled` is absent for configs below version 21, installed
`plugins/*/plugin.yaml|yml` manifests are grandfathered into the allow-list unless listed in
`plugins.disabled`; no installed plugins yields an empty allow-list with the opt-in notice.
Evidence: `config_cli::migrate_grandfathers_installed_plugins`.

Open gaps: bundled-plugin handling, plugin provenance and the rest of the migration ladder.

## Config migration 40 → 41 (legacy Bot Mode SOUL section)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_41` and
`bots/roster_probe.py::strip_legacy_protocol` at the pinned commit. Rust: `hermes config migrate`
in `crates/cli/src/config_cmd.rs`, with `strip_legacy_protocol` and `roster_souls`.

Ported: for configs below version 41, the `## Messaging other agents` section through the next
`## ` heading (or EOF), plus the blank lines before it, is removed from every roster `SOUL.md`
(default profile and live named profiles), leaving later headings intact and reporting the
cleaned profile names. Files without the heading are untouched. Evidence:
`config_cli::migrate_strips_the_legacy_bot_mode_section_from_roster_souls`.

Open gaps: tombstone/staging-dir filtering in roster enumeration and BOM-preserving rewrites.

## Config migration 13 → 14 (legacy stt.model)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_14` at the pinned commit. Rust: `hermes
config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 14, a flat `stt.model` moves into `stt.local` when the provider
is `local`/`local_command` and the value is a known faster-whisper model, or into
`stt.<provider>` otherwise; an explicit nested `model` is preserved and the flat key is removed.
Evidence: `config_cli::migrate_moves_legacy_stt_model_to_the_provider_section`.

Open gaps: the remaining migration ladder (24→25 catalog TTL, 30→32 verify-on-stop, 54→55
left-core) and the post-migration suspicious-MCP disable pass.

## Config stale-default rewrite ladder

Upstream: the `_rewrite_key`/`_rewrite_stale_default` entries in `hermes_cli/config_migrations.py`
at the pinned commit. Rust: `hermes config migrate` in `crates/cli/src/config_cmd.rs`, with
`section_value`, `text_section_value` and `write_config_key`.

Ported (only while the raw config still holds the old default; explicit user values are kept):
`model_catalog.ttl_hours` 24 → 1, `agent.verify_on_stop` missing/`auto` → false and literal true
→ false, `display.background_process_notifications` `all` → `concise`,
`delegation.max_iterations` 50 → 250, `delegation.max_concurrent_children` 3 → 10, drop the
seeded `model_catalog.ttl_hours: 1` unless `ttl_minutes` is explicit, drop
`cron.model_drift_guard`, `gateway.multiplex_profile_allowlist` and
`cron.bot_chat_delivery_timeout_seconds`, drop `compression.threshold_tokens: 256000`, and
`agent.clarify_timeout` 3600 → 90. Evidence:
`config_cli::migrate_rewrites_the_stale_defaults_ladder` and
`config_cli::migrate_preserves_explicit_values_on_the_stale_default_ladder`.

Open gaps: 11→12 custom providers, 52→53 browser migration, 54→55 left-core recording, the
post-migration suspicious-MCP disable pass and per-step failure retries.

## Config post-migration suspicious-MCP disable

Upstream: `hermes_cli/config_migrations.py::disable_suspicious_mcp_servers` at the pinned commit.
Rust: `hermes config migrate` in `crates/cli/src/config_cmd.rs`, using the shared
`crates/cli/src/mcp_security.rs` heuristics.

Ported: after the migration ladder, every `mcp_servers` entry flagged by the MCP heuristics is
marked `enabled: false` with per-issue warnings, keeping the stanza for auditability. The pass
also runs when the config is already at the latest version. Evidence:
`config_cli::migrate_disables_suspicious_mcp_servers`.

Open gaps: wrapper peeling, exfil-hint correlation, dot-carrying server names in the document
writer and save/spawn-time enforcement.

## Config migration 51 → 52 (browser retirement)

Upstream: `hermes_cli/config_migrations_browser.py::migrate_to_52` at the pinned commit. Rust:
`hermes config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: for configs below version 52, `browser.backend` is dropped (with the off opt-out notice or
the backend-specific reason) and `browser.extension_control` removed. `AGENT_BROWSER_EXECUTABLE_PATH`,
`PROFILE`, `ARGS`, `HEADED` and `ENGINE` from the profile `.env` move into `browser.executable_path`,
`user_data_dir`, `chromium_args`, `headed` and `engine` unless the config value already won; a
relative profile is pinned to an absolute path with the startup note. Evidence:
`config_cli::migrate_moves_agent_browser_env_and_drops_the_retired_keys` and
`config_cli::migrate_keeps_browser_values_that_already_won_over_the_env`.

Open gaps: exact `pm` store roots (approximated), served-profile env routing, tilde/cwd fidelity,
Camofox left-core recording and deferred startup notices.

## Config migration floor, unversioned gating and step 55

Upstream: `hermes_cli/config.py::run_migrations` and `hermes_cli/config_migrations.py` at the
pinned commit. Rust: `hermes config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: an explicit `_config_version` below 12 is refused without writing (support-floor
message); an unversioned config runs only the legacy-key steps (`12, 14, 16, 17, 29, 33, 38, 39,
42, 43, 46, 50, 51, 52, 56`) and is then stamped; steps 46/50 re-run past their stamp. Missing
schema defaults are reported, not materialised. Step 54 → 55 records core-era DingTalk/WeCom use
in `_left_core_used` (platform block enabled, credentials in `extra`/`.env`, selected toolsets, or
the DingTalk webhook). Evidence: `config_cli::migrate_refuses_configs_below_the_support_floor`,
`config_cli::migrate_runs_only_legacy_steps_on_an_unversioned_config` and
`config_cli::migrate_records_labs_platform_use_for_step_55`.

Open gaps: per-step failure retries/stamping (a failed step aborts without a partial stamp),
merged gateway config for platform use, and interactive required-key prompts.

## Config migration 11 → 12 (custom providers)

Upstream: `hermes_cli/config_migrations.py::_migrate_to_12` plus
`hermes_cli/config_providers.py::_custom_provider_entry_to_provider_config` at the pinned commit.
Rust: `hermes config migrate` in `crates/cli/src/config_cmd.rs`, with
`legacy_custom_provider_to_provider`.

Ported: the legacy `custom_providers` list becomes `providers:` entries keyed by the kebab-case
display name (or URL hostname, or `endpoint-<n>`), with collision suffixes; camelCase aliases map
to snake_case, `api_mode`/`transport` canonicalizes, models (list or mapping) and headers normalize,
`context_length`/`rate_limit_delay`/`discover_models`/`extra_body`/SSL/capabilities carry over,
`api_key` `no-key` placeholders drop, an empty display name drops `name`, and the legacy list is
removed. Evidence: `config_cli::migrate_converts_custom_providers_to_the_providers_section`.

Open gaps: unknown-key/camelCase warnings, `gemini_api` passthrough, URL-parse edge cases and the
54→55 left-core recording.

## Plugins list/show/enable/disable

Upstream: `hermes_cli/plugins_cmd.py` (`_discover_all_plugins`, `_scan_level`,
`_plugin_status`) and `hermes_cli/plugins_cmd_listing.py` (`cmd_list`, `cmd_show`) at the pinned
commit. Rust: `hermes plugins` in `crates/cli/src/plugins_cmd.rs`.

Ported: discovery scans `plugins/` at depth 0 (skipping `memory`, `context_engine`,
`computer_use`, `model-providers`, `config_backends`) and one nested level, reading `plugin.yaml`/
`plugin.yml` or portable `plugin.json`; keys are the manifest name at the top level and
`<dir>/<child>` for nested plugins. Status resolves `plugins.disabled` first, then
`plugins.enabled`, matching key, manifest name and bare leaf. `list` renders a table, `--plain` and
`--json`, with `--enabled`, `--user` and `--no-bundled` filters; `show` prints name, version,
description, status, source, key, emits/listens and the declared settings count; `enable`/`disable`
move the canonical key between the two selection lists. Evidence:
`plugins_cli::plugins_list_reports_status_version_and_source`,
`plugins_cli::plugins_show_reports_key_emits_and_settings`,
`plugins_cli::plugins_enable_and_disable_update_the_selection`,
`plugins_cli::plugins_config_prints_declared_settings_without_a_terminal` and
`plugins_cli::plugins_capabilities_report_declared_grants_and_legacy_keys` and
`plugins_cli::plugins_auto_update_shows_and_sets_the_flag` and
`plugins_cli::plugins_remove_deletes_the_tree_and_clears_the_selection` and
`plugins_cli::plugins_idle_tasks_list_pause_and_resume` and
`plugins_cli::plugins_validate_reports_manifest_checks` and
`plugins_cli::plugins_pack_export_pins_git_plugins_and_warns_on_local_ones` and
`plugins_cli::plugins_pack_show_reviews_a_pack_and_rejects_invalid_entries`.

`config` (aliases `configure`/`settings`) prints each `config_schema` field with its current
`plugins.entries.<id>.settings` value or default, secret env presence (never the value), declared
`requires_env` entries and the storage location; without fields it reports that the plugin has no
settings.

`capabilities` prints declared manifest capabilities (dropping unknown ids) against
`plugins.entries.<id>.granted_capabilities`, marks deprecated legacy `allow_*` gates, and shows
extra grants not declared in the manifest; a named plugin without capabilities reports
`declared: (none)`.

`auto-update` (alias `autoupdate`) reads `plugins.auto_apply` and `plugins.auto_update_check_hours`
(default 24), prints the state and interval, and writes `plugins.auto_apply` for `on`/`off`,
clearing `plugin-update-checks/last-run` when enabled so the gateway checks on its next tick.

`remove` (aliases `rm`/`uninstall`) resolves a manifest name, key or unique leaf, unlinks a
top-level symlink without touching its target, otherwise deletes the plugin tree, and clears the
key/name/leaf aliases from `plugins.enabled`/`plugins.disabled` plus `plugins.entries.<key>`.

`idle-tasks` reads `<profile>/plugin-data/*/idle-tasks/*.json`, fills missing state fields, lists
`plugin:task  status  runs=…  last=…  next=…` (computing the next due time from `last_run_at` plus
`interval_hours`) with the last summary/error, filters by plugin, and writes `paused` for
`--pause`/`--resume`.

`validate` checks a plugin directory's manifest parse and required fields, `requires_hermes`
spec syntax, `config_schema` types/required flags, `requires_env` UPPER_SNAKE entries, known
capability ids and a loadable entry (`__init__.py`, `desktop/plugin.js`, `plugin.json` or
`provides_locales` + `locales/`), printing plain checks or a JSON report and exiting non-zero on
failure.

`pack export` emits a `hermes-pack.yaml` with the pack name/description/version and one
`repo`/`ref` entry per top-level plugin that has a `.git` origin remote and a HEAD commit,
normalizing git/HTTPS URLs to `owner/repo`; `--enabled-only` filters by the selection lists and
local-only plugins become warning comments instead of entries.

`pack show` parses a local pack, accepts the nested `pack:` form, requires a name and a non-empty
`plugins` list, validates each entry's `name`/`repo` and exact 40-hex `ref` (plus optional
`subdir`), refuses reserved (`granted_capabilities`, `allow_*`) and secret-shaped config keys, and
prints the review table with config seeds, skills and the third-party-code warning.

Open gaps: bundled and entry-point plugins, install/update/remove/search/pack, capability consent
and admission, dependency resolution, provenance pins, gateway reload hints, toolset toggles, the
interactive editor and the settings writer.

## Config show compression limits and skill settings

Upstream: `hermes_cli/config_show.py` (`_show_compression_section`, `_show_skill_settings`) at the
pinned commit. Rust: `hermes config show` in `crates/cli/src/config_cmd.rs`.

Ported: the compression section prints a positive `compression.threshold_tokens` as a thousands-
separated token cap and the `compression.target_ratio` percentage. Skill config declarations under
`metadata.hermes.config` in profile `SKILL.md` files are discovered (depth-limited, symlinks
skipped), deduplicated by key, filtered by `skills.disabled`, and rendered with the stored
`skills.config.<key>` value or declared default and the owning skill name. Evidence:
`config_cli::show_reports_compression_limits_and_skill_settings`.

Open gaps: bundled skill roots, platform-compatibility filtering, `~`/`$HOME` path expansion in
skill defaults, the managed-scope banner and the install path line.

## Sessions bulk export with age filter and manifest

Upstream: `hermes_cli/sessions_cmd.py::_cmd_export`/`_export_markdown` and
`hermes_cli/session_export_md.py::append_manifest_entry` at the pinned commit. Rust:
`hermes sessions export` in `crates/cli/src/main.rs`.

Ported: without `--session-id`, `--format md|qmd` requires at least one filter, accepts
`--older-than` (bare days or `s`/`m`/`h`/`d`/`w` durations), `--newer-than`, `--before`/`--after`
(durations or ISO dates), `--source` and `--title`, previews candidates with `--dry-run`, writes
`<id>.<ext>` into the output directory (default `sessions/exports/`), skips existing files unless
`--force`, and appends `manifest.jsonl` entries carrying session id, path, format, message count,
SHA256 and export time. Other formats still require `--session-id`. Evidence:
`sessions_export::bulk_markdown_export_filters_by_age_and_writes_a_manifest` and
`sessions_export::bulk_export_supports_dry_run_and_time_filters` and
`sessions_export::qmd_export_deletes_the_session_after_verification`.

Single-session qmd exports accept `--delete-after-verified --yes`: the digest and identity lines
are verified and only then are the session's rows deleted; md deletion verification is not ported.

Open gaps: `--upload`, `--delete-after-verified`, lineage export, other filters, title-slug
filenames and the 200-row listing bound.

## Checkpoints status and clear

Upstream: `hermes_cli/checkpoints.py` and `agent/checkpoints/maintenance.py::store_status`/
`clear_all`/`clear_legacy` at the pinned commit. Rust: `hermes checkpoints` in
`crates/cli/src/checkpoints_cmd.rs`.

Ported: bare `checkpoints` (and `status`/`list`) reports the profile's checkpoint base, total and
store/legacy sizes, project count and up to `--limit` projects with workdir, commit count from
`refs/hermes/<hash>`, last-touch age and live/orphan state, plus legacy archive names/sizes.
`clear --force` deletes the whole base and `clear-legacy --force` deletes `legacy-*` archives,
reporting reclaimed bytes; without `--force` both abort. `prune` deletes orphan projects (missing
workdir; previewed and aborted unless `--force`, or skipped with `--keep-orphans`), stale projects
older than `--retention-days`, and old `legacy-*` archives, deleting `refs/hermes/<hash>`, indexes
and metadata and reporting scanned/orphan/stale/error counts and reclaimed bytes. Evidence:
`checkpoints_cli::checkpoints_status_reports_projects_and_legacy_archives` and
`checkpoints_cli::checkpoints_clear_legacy_and_clear_require_confirmation` and
`checkpoints_cli::checkpoints_prune_removes_orphans_stale_projects_and_old_archives`.

Open gaps: `prune`/GC retention and size caps, pre-v2 shadow repo handling, orphan confirmation
binding and interactive prompts.

## xAI retirement migration

Upstream: `hermes_cli/xai_retirement.py` and `hermes_cli/migrate.py::cmd_migrate_xai` at the
pinned commit. Rust: `hermes migrate xai` in `crates/cli/src/migrate_xai.rs`.

Ported: scans `principal.model`, `model.default`, scalar `model`, `auxiliary.<slot>.model`,
`delegation.model`, `tts.xai.model` and `plugins.image_gen.xai.model` for the eight retired
grok models (stripping `x-ai/`/`xai/` prefixes), reports each slot with its replacement and the
non-reasoning `reasoning_effort: none`, dry-runs by default, and with `--apply` rewrites the
present slots and sets the effort on the slot's parent mapping, backing up `config.yaml` under
`backups/config/` unless `--no-backup`. Evidence:
`migrate_cli::migrate_xai_dry_run_reports_and_apply_rewrites_with_a_backup`.

Open gaps: agent-import migration (`hermes migrate <agent>`), `migrate relay`, and
principal/scalar-parent effort placement.

## Config migration floor, unversioned gating and step 55

Upstream: `hermes_cli/config_migrations.py::run_migrations` and `_migrate_to_55` at the pinned
commit. Rust: `hermes config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: an explicit `_config_version` below 12 is refused without a write (support-floor notice);
a config without `_config_version` runs only the legacy-key steps (12, 14, 16, 17, 29, 33, 38, 39,
42, 43, 46, 50, 51, 52, 56) and then stamps the latest version. Steps 46 and 50 re-run past their
stamp. Step 54 → 55 records `_left_core_used` for DingTalk and WeCom/WeCom-callback use (platform
block, credentials or toolsets) so the Labs plugin install can run later. Evidence:
`config_cli::migrate_refuses_configs_below_the_support_floor`,
`config_cli::migrate_runs_only_legacy_steps_on_an_unversioned_config` and
`config_cli::migrate_records_labs_platform_use_for_step_55`.

Open gaps: per-step failure stamping (a failing step aborts the write instead of stamping the
previous version), exact merged gateway-config/platform predicates and Labs install itself.

## Sessions inventory edge cases

Upstream: the persistence session inventory and export paths at the pinned commit. Rust:
`hermes_sqlite::{lookup_session_target,list_sessions_filtered,session_stats,skill_scaffolded_sessions}`
and `hermes sessions` in `crates/cli/src/main.rs`.

Ported: metadata-only sessions resolve (exact, title and prefix over messages plus metadata) and
open for delete/rename/pin/archive/export; archived rows are hidden from listings unless pinned;
NULL sources count as `cli` in `--source cli` and stats; archive/prune/pinned scans accept up to
100,000 rows; markdown exports use the QMD renderer's frontmatter and SHA256 block; qmd/md exports
refuse an existing file without `--force`; export paths with spaces work; retitle-skills reads only
the first active user message. Evidence:
`sessions_list::{hides_archived_rows_keeps_pins_and_counts_null_sources_as_cli}`,
`sessions_delete::deletes_a_metadata_only_session`,
`sessions_prune::prunes_more_than_two_hundred_candidates`,
`sessions_export::md_export_has_frontmatter_and_qmd_refuses_overwrite_and_paths_with_spaces` and
`sessions_retitle::ignores_skill_scaffolds_after_the_first_user_message`.

Open gaps: compression-lineage projection, WAL-active writer detection beyond refusing sidecars,
and routing/media cleanup.

## Sessions CR fixes

Upstream: `hermes_cli/sessions_cmd.py`, `persistence/sqlite/conversation/_store/sessions.py`
and `hermes_cli/session_export_md.py` at the pinned commit. Rust: `crates/sqlite/src/lib.rs`
and `crates/cli/src/main.rs`.

Ported: metadata-only sessions resolve by id/title/prefix and open for delete/rename/pin/archive/
export; `sessions list` hides archived rows (pinned archived rows remain, `--all` brings back
automated/empty but not archived); NULL-source native rows match `--source cli` and count as
`cli` in stats; archive/prune/pinned candidate scans are unbounded while `sessions list` keeps
its 200-row page cap; Markdown exports carry frontmatter and the verification SHA256; single
md/qmd exports refuse an existing file unless `--force`; paths with spaces work; `retitle-skills`
only considers the first active user message. Evidence:
`sessions_list::{archived_rows_hide_but_pinned_archived_and_null_source_rows_remain,
hides_archived_rows_keeps_pins_and_counts_null_sources_as_cli}`,
`sessions_delete::deletes_a_metadata_only_session`,
`sessions_prune::{archived_sessions_are_excluded_unless_requested,
prunes_more_than_two_hundred_candidates}`,
`sessions_export::md_export_has_frontmatter_and_qmd_refuses_overwrite_and_paths_with_spaces` and
`sessions_retitle::ignores_skill_scaffolds_after_the_first_user_message`.

Open gaps: lineage projection/pagination, live-writer sidecar detection (reads still refuse any
sidecar), and md delete-after-verified verification.

## Sessions inventory edge cases

Upstream: the persistence session inventory and export paths at the pinned commit. Rust:
`hermes_sqlite::{lookup_session_target,list_sessions_filtered,session_stats,skill_scaffolded_sessions}`
and `hermes sessions` in `crates/cli/src/main.rs`.

Ported: metadata-only sessions resolve and open for delete/rename/pin/archive/export; archived rows
are hidden from listings unless pinned; NULL sources count as `cli` in `--source cli` and stats;
archive/prune/pinned scans accept up to 100,000 rows; Markdown exports carry the QMD renderer's
frontmatter and SHA256 block; qmd/md exports refuse an existing file without `--force`; export
paths with spaces work; retitle-skills reads only the first active user message. Evidence:
`sessions_list::hides_archived_rows_keeps_pins_and_counts_null_sources_as_cli`,
`sessions_delete::deletes_a_metadata_only_session`,
`sessions_prune::prunes_more_than_two_hundred_candidates`,
`sessions_export::md_export_has_frontmatter_and_qmd_refuses_overwrite_and_paths_with_spaces` and
`sessions_retitle::ignores_skill_scaffolds_after_the_first_user_message`.

Open gaps: compression-lineage projection, active-writer detection beyond refusing sidecars, and
routing/media cleanup.

## Cron manual runs and lifecycle CR fixes

Upstream: `hermes_cli/cron.py::{cron_run,cron_resume,cron_pause,cron_edit,cron_cancel}` and the
jobs store at the pinned commit. Rust: `crates/cli/src/{cron_run,cron_edit,cron_list}.rs` and
`crates/sqlite/src/cron_claims.rs`.

Ported: `cron run` accepts paused/disabled jobs and a missing `next_run_at`, then advances
`last_run_at`, `last_status`, `next_run_at`, state and repeat counts; a failed one-shot keeps its
occurrence for retry. `cron resume` fills a missing `next_run_at` for once/interval/cron schedules;
`cron pause` refuses finished jobs; `cron edit` resolves by id/prefix/name, validates timezone and
grace against the post-edit schedule kind, and clears model/provider/base-url pins with an empty
value. `cron cancel` releases the exact claim token and records a `cancelled` terminal outcome.
`jobs.json` writes take a create-new lock. Evidence:
`cron_run::{runs_paused_jobs_and_jobs_without_next_run_at,
manual_turn_is_fenced_and_leaves_python_store_unchanged}` and
`cron_create::{resume_fills_missing_next_run_and_pause_refuses_completed_jobs,
edit_validates_timezone_and_grace_against_the_new_kind_and_clears_pins}`.

Open gaps: `--pin` still locks the current main model over an existing pin, live-process
interruption, and stale-lock recovery.

## Approvals, hooks, webhook and MCP CR fixes

Upstream: approvals/hooks/webhook/MCP command paths at the pinned commit. Rust:
`crates/cli/src/{approvals_cmd,approvals_suggest,hooks_cmd,webhook_cmd,mcp_cmd}.rs` and
`crates/sqlite/src/lib.rs`.

Ported: `approvals test` reads `HERMES_YOLO_MODE` from the profile `.env`; `approvals suggest`
filters payloads by message timestamps, parses OpenAI `tool_calls` payloads, and force-redacts URL
credentials and query secrets. `hooks doctor` resolves `bash /path/script` and `~/script` paths;
`hooks test` prints parsed JSON output. Webhook updates preserve stored `signature: false` and
`enabled: false`. `mcp add` refuses suspicious entries, requires `--token` for `--auth header` and
writes the bearer header; `mcp remove` confirms (or takes `--yes`). Evidence:
`approvals_test::profile_env_yolo_mode_bypasses_dangerous_patterns`,
`approvals_suggest::openai_tests::{parses_openai_tool_calls,
redacts_url_credentials_and_query_secrets}`, `hooks_cli::doctor_checks_shell_wrapped_and_home_scripts`,
`webhook_cli::update_preserves_false_signature_and_enabled_flags` and
`mcp_add_remove::{refuses_suspicious_entries_and_writes_header_tokens}`.

Open gaps: approvals deny rules and normalized tracing; hook secret scrubbing/process groups;
webhook gateway reception; MCP discovery/auth and gateway cleanup.

## Config, doctor and status CR fixes

Upstream: config show/check/set, doctor and status command paths at the pinned commit. Rust:
`crates/cli/src/{config_cmd,doctor_cmd,status_cmd}.rs`.

Ported: `config show` reads a bare scalar `model:`; `config check` accepts `mcp-*`, `no_mcp` and
`hermes-<platform>` toolset names; `config set` redirects root `provider`/`base_url` and `api_base`
into the model section and keeps container-type guards. `doctor` validates model and auxiliary
provider credentials and `--fix` coerces a scalar `model:` into a model section while migrating
stale root keys. `status` prints the ESTOP banner and honors `TERMINAL_ENV` for the terminal
backend. Evidence: `config_cli::{show_reads_a_bare_scalar_model_and_check_accepts_plugin_toolsets,
set_redirects_root_provider_and_api_base_into_the_model_section}`,
`doctor_cli::validates_model_provider_credentials_and_coerces_scalar_model` and
`status_cli::status_shows_estop_and_terminal_env_override`.

`config check` counts only real user options: bookkeeping `_` keys are skipped and a partial
`moa.presets` map is treated as authoritative. `config set` replaces an empty flow root (`{}`)
with a block root, so a fresh profile is editable. Evidence:
`config_cmd::missing_paths_tests::bookkeeping_and_named_preset_maps_are_not_counted_as_missing`,
`config_cli::{migrate_refuses_an_explicit_version_below_the_floor,unversioned_configs_run_only_legacy_steps_and_are_stamped,migrate_from_v44_adds_connections_and_updates_known_toolsets,migrate_keeps_a_neutral_personality_and_an_auto_summary_provider,config_set_edits_a_flow_style_empty_root}`.
Open gaps: required-env rows and saved-configuration diagnostics in config check, platform-display
set guards, doctor OAuth/provider probes, and status PID/lock/OAuth rows.

## MoA, prompt-size, backup and profile CR fixes

Upstream: MoA delete, prompt-size platform selection, quick-backup manifest and profile alias/delete/
create at the pinned commit. Rust: `crates/cli/src/{moa_cmd,prompt_size,backup_cmd,profile_alias}.rs`
and profile actions in `crates/cli/src/main.rs`.

Ported: `moa delete` edits only the raw preset mapping and preserves every other preset's settings;
`prompt-size --platform` resolves that platform's toolsets; quick snapshots write the upstream
manifest metadata (`id`, `timestamp`, `label`, `file_count`, `total_size`, `files`, `failed_dbs`,
`oversized_skipped`); profile aliases reject collisions with PATH commands and profile names;
`profile delete` requires typing the profile name (or `--yes`); `profile create --clone --no-skills`
is refused. Evidence: `moa_cli::delete_preserves_other_preset_settings`,
`prompt_size::platform_flag_resolves_that_platforms_toolsets`,
`backup_cmd::tests::quick_snapshot_copies_files_and_writes_a_manifest`,
`profile_alias::alias_rejects_a_name_already_on_path`,
`profile_delete::delete_requires_typing_the_profile_name` and
`profile_clone::clone_refuses_no_skills`.

Open gaps: interactive MoA configure, prompt section tiers/per-skill tables, full zip backup/restore,
and profile routing cleanup.

## Insights and provider registry CR fixes

Upstream: insights and the provider registry at the pinned commit. Rust:
`crates/sqlite/src/insights.rs` and `crates/providers/src/registry.rs`.

Ported: insights filters sessions by `started_at` (not ended-or-started) and excludes reasoning
tokens from token totals because they are already inside output tokens. Provider aliases include
`lm-studio`/`lm_studio`, `or` and `claude-oauth`; Meta and Router accept `META_API_KEY`/
`ROUTER_API_KEY` fallbacks; LM Studio requires no credential; Meta/Router declare Codex Responses
and xAI declares chat completions. Evidence:
`insights_cli::filters_by_started_at_and_excludes_reasoning_from_token_totals` and
`hermes_providers::registry::cr_tests::aliases_and_credential_variants_match_upstream`.

Open gaps: per-model residual reconciliation, live catalogs/picker and plugin-provided providers.

## Session, cron and helper P2 CR fixes

Upstream: session export/import/prune, `session_search`, cron notepad, `skills trust` and
`bundles` at the pinned commit. Rust: `crates/{cli,sqlite}/src` modules for each.

Ported: session search orders on the real `messages.sequence` (falling back to `id`/`rowid`);
trace export uses the stored model, git branch and cwd instead of `unknown`/empty; QMD
`updated_at` follows the last message timestamp; `sessions prune` defaults to 90 days; JSONL
import decodes invalid UTF-8 lossily instead of dropping lines; `skills trust` reads list and
comma/newline string forms; `bundles` expands a leading `~` in `HERMES_BUNDLES_DIR`; the cron
notepad cap is enforced inside one transaction. Evidence:
`hermes_sqlite::session_search::tests::finds_sessions_and_marks_the_snippet`,
`sessions_export_trace::trace_uses_session_model_and_git_branch`,
`sessions_export_qmd::updated_at_uses_the_last_message_time`,
`sessions_prune::prune_defaults_to_ninety_days`,
`hermes_cli::sessions_import::utf8_tests::reads_lines_with_invalid_utf8_lossily`,
`skills_trust::reads_string_form_trusted_dirs` and
`hermes_sqlite::cron_notepad::tests::a_rejected_set_leaves_the_store_unchanged`.

Open gaps: gateway import, lineage export, upload paths and cron profile-zone timestamps.

## Account usage windows

Upstream: `hermes_cli/subcommands/usage.py`, `agent/account_usage.py` and the `/usage` block at the
pinned commit. Rust: `hermes usage` in `crates/cli/src/usage_cmd.rs`.

Ported: `usage` resolves the explicit `--provider` or the profile's `model.provider`, fetches
OpenRouter's `/credits` and `/key` endpoints with the profile/pooled credential (or
`OPENROUTER_API_KEY`), renders the upstream account block (remaining/used percentages, resets,
credits balance, API-key usage totals) or the stable JSON document, and exits 1 with one stderr
line when no credential or endpoint is available. The earlier local token/cost report remains
under the port-only `--local` flag. Evidence: `usage_account::{account_usage_json_reports_openrouter_credits_and_quota,account_usage_human_block_shows_remaining_percent_and_reset,account_usage_exits_one_without_a_credential,account_usage_names_an_unsupported_provider}`
and `usage_cli::{usage_reports_totals_and_models,usage_json_and_empty_store}`.

Open gaps: Codex and Anthropic OAuth fetches, banked-reset redemption, plugin usage hooks, cache
identity slots and billing views.

## Hydrated run controls

Upstream: `/v1/runs/{id}/stop` and `/steer` (`gateway/platforms/api_server_runs.py`) at the pinned
commit. Rust: `crates/gateway/src/api_server/runs.rs`.

Ported: a run hydrated from the durable store after a restart has no live turn in this process, so
`stop` answers 409 `run_not_active` instead of marking it stopping, and `steer` answers 409
`run_not_accepting_steer` instead of queuing text into a queue no turn drains. Evidence:
`hermes_gateway::api_server::runs::tests::hydrated_runs_refuse_stop_and_steer`.

Open gaps: durable events, session authority behind clarify/resolve-unknown and room-grant
retention.

## Snapshot and recovery atomicity

Upstream: `hermes_cli/backup.py` quick snapshots and `persistence/sqlite/admin/_recovery.py` at the
pinned commit. Rust: `hermes_sqlite::{snapshot_database,recover_session_database}`.

Ported: `snapshot_database` builds the `VACUUM INTO` copy beside the destination and renames it
only after success, so a failed attempt keeps the previous snapshot; a destination equal to the
source is refused. `recover_session_database` fingerprints the source bundle before and after
copying its sidecars, refuses a source that changed mid-copy, stages the rebuilt database beside
its destination and renames it only after the copy commits, so a failure leaves no partial output.
Evidence: `snapshot_tests::{a_failed_snapshot_keeps_the_existing_destination,a_snapshot_refuses_to_replace_its_source,a_successful_snapshot_replaces_the_destination,a_failed_recovery_leaves_no_output_database}`.

Open gaps: rowid-range salvage, chunked progress, work-dir selection and the recovery verdict.

## Config migration failure stamping

Upstream: `hermes_cli/config.py::migrate_config` and `config_migrations.run_migrations` at the
pinned commit. Rust: `hermes config migrate` in `crates/cli/src/config_cmd.rs`.

Ported: each ladder step runs in a fallible closure; the first failure prints upstream's warning,
stops later steps, and limits the stamp to the step before it (`max(current, failed - 1)`), while an
unversioned config that failed stays unversioned. Evidence:
`config_cli::{a_failed_step_is_not_stamped_over,an_unversioned_failed_config_stays_unversioned}`.

Open gaps: interactive required-key prompts and upstream's ascending step order.

## Web tools

Upstream: `tools/web_tools.py`, `web_tools_extract.py`, `web_tools_truncate.py`,
`plugins/web/firecrawl/provider.py`, `utils/url_safety.py` at the pinned commit.
Rust: `crates/cli/src/web.rs` and `web/{safety,text,tests}.rs`; `--toolset web`
and gateway `platform_toolsets` entry `web`.

Ported: the `web_search` and `web_extract` schemas verbatim (toolset `web`);
the Firecrawl backend over REST (`POST /v2/search`, `POST /v2/scrape` with
`formats: ["markdown"]`, `timeout: 60000`), cloud `https://api.firecrawl.dev`
with `FIRECRAWL_API_KEY` as a bearer token, or a self-hosted
`FIRECRAWL_API_URL` (with or without a key). Search: limit default 5, clamped
1 to 100, hits sliced to the limit, `{"success": true, "data": {"web": [...]}}`,
empty-query error, `Firecrawl search failed: ...` and the
`Error searching web: Web tools are not configured. ...` text. Extract: at
most five URLs, string or `{url|href}` items with upstream's invalid-item error,
whole-call refusal for a URL carrying a provider token (also percent-encoded),
per-URL refusal of private, loopback, link-local, CGNAT, reserved, ULA and
cloud-metadata targets (DNS-resolved, fail closed, ambiguous authorities such
as userinfo or backslash refused, IPv4-mapped IPv6 seen through, redirect
target re-checked), `HERMES_ALLOW_PRIVATE_URLS` (explicit false wins over config) and
`security.allow_private_urls` / legacy `browser.allow_private_urls` lifting everything but the
metadata floor, `security.fake_ip_ranges` (undeclarable ranges dropped, default empty), the
trusted `multimedia.nt.qq.com.cn` HTTPS host, `HTTP <code> from origin[: reason]` for origin errors, the
60 second scrape timeout text, char budget 15000 (clamped 2000 to 500000) with
the 75/25 head and tail window, line snapping, `[TRUNCATED]` footer,
`[IMAGE: alt]` placeholders, binary-payload errors, `{"results": [{url, title,
content, error}]}` shape, and "Content was inaccessible or not found". Errors
are bounded to 2048 characters and page text and errors pass the provider-token
mask. Vendor response bodies are capped at 16 MiB. Both tools are read-only
external calls with no approval prompt upstream; they are `ReplaySafe`, so
recovery after an interruption re-issues the read.

Tests (mock Firecrawl server on a loopback port, public literal IPs as page
targets so nothing leaves the machine): search shape, limit, auth header,
backend failure, missing credentials, extract content, private and metadata
blocking without a backend call, redirect into private space, secret URLs,
truncation, limit clamping, origin errors, binary and image pages, token
masking, invalid items, the five-URL cap, toolset wiring, and SSRF unit cases.

Result caches (`tools/web_result_cache.py`, `web/cache.rs`): `web_search` is memoized in
process, keyed by (backend name, case-folded whitespace-collapsed query, limit bucket), with
a per-key single-flight lock so concurrent identical queries share one vendor call. The
vendor is asked for the bucketed count (10/20/50/100, rounding up) and the caller's count is
sliced out; only `success: true` responses are stored. `web_extract` caches each successful
page on disk under the profile's `cache/web` (a legacy `web_cache` directory is kept when it
exists and the new one does not): body `{host-slug}-{sha256(url\nmarkdown\nbackend)[:16]}.cache.md`
and the sidecar `extract-index.json` (digest to `url`, `file`, `title`, `fetched_at`,
`content_sha256`, `final_url`, newest 500 kept, atomic replace). `web.cache_enabled`
(default on), `web.cache_ttl_minutes` (default 20, clamped 1 to 1440) and
`web.cache_exempt_hosts` (exact, `*.` or parent domain) are read; loopback, private, LAN and
single-label hosts are never cached; pages over 2,000,000 characters are skipped. A hit sits
after the secret-URL, private-URL and website-blocklist gates, is refused as a miss when the
index path escapes `cache/web`, the body no longer matches its recorded digest (when a
`final_url` or digest exists), or the recorded `final_url` now fails the blocklist or the
private-address check; the live fetch then re-gates the redirect. Hits go through the normal
truncation pipeline and report the requested URL. Tests: `web/tests.rs` (memo sharing,
TTL, failures, disabled, cache layout, exemptions, blocklist on final URL, tampered body)
and config parser tests.

Backends and selection: Tavily (`/search`, `/extract`, `TAVILY_BASE_URL`),
Perplexity (`/search`, `/sdk/content/snippets` with the URL-path-word query,
`PERPLEXITY_BASE_URL`), Exa (REST `/search`, `/contents`), Parallel (REST
`/v1beta/search`, `/v1beta/extract`, `PARALLEL_SEARCH_MODE`), Keenable (keyed
`/v1/search`, per-URL `/v1/fetch`, origin-error detection), SearXNG
(`SEARXNG_URL`, score-sorted) and Brave free (`BRAVE_SEARCH_API_KEY`, count cap
20), with upstream's result shapes, positional extract alignment ("Extract
backend returned no result for this URL"), redirect-target re-gating, vendor
error texts, and the search-only extract refusal. `web.search_backend` /
`web.extract_backend` pin one capability, `web.backend` serves both (`nous`
maps to Firecrawl), and with nothing stored the first credentialed backend wins
(tavily, perplexity, exa, parallel, keenable, firecrawl, searxng, brave-free,
else firecrawl). A stored name the port lacks fails with the strict-selection
error. Credentials resolve through `credentials::secret`; the `web` config
section is read from the profile's `config.yaml`
(`hermes_config::web::WebConfig`). Tests drive each backend against loopback
servers (`web/backend_tests.rs`).

Open gaps: DDGS, xAI, OpenAI-native and the Nous Tool Gateway / managed
Perplexity; the keyless tiers (Tavily/Exa/Parallel/Keenable without a key
report the missing-key error) and `web.provider_tier` (they need the keyless MCP ring,
which is not ported); Exa and Parallel are
spoken to over REST rather than their SDKs, so SDK-specific error wording
differs (`<Vendor> <kind> failed: HTTP <code>: <body>`); config values for credentials (the selected profile `.env` and process environment are read); managed-scope pins of `allow_private_urls` and `fake_ip_ranges`, netmask-form CIDR entries; the keyless rescue ring and keyless Firecrawl cloud; storing the full text
of truncated pages (the footer uses upstream's "could not be stored" variant
because `read_file` cannot reach `cache/web`); `web.extract_char_limit` and
`web.extract_timeout` config; HTTP `Interrupted` cancellation; the `search`
subset toolset; `WEB_TOOLS_DEBUG` logs; DNS pinning at connect time (the
backend, not Rust, fetches pages, so rebinding applies to Firecrawl).


`security.website_blocklist` (`tools/website_policy.py`, `plugins/web/firecrawl/provider.py`,
`tools/web_tools_extract.py`): ported in `web/policy.rs` and
`hermes_config::web::WebsiteBlocklist`. Domains and shared files (relative paths
against the profile, `~`, BOM, comments, URL-form rules, de-duplicated by
pattern and source) normalize to hosts; bare hosts match exactly or as a parent
domain and `*.` rules glob. `web_extract` refuses a blocklisted URL before any
backend call and again for a redirect target (after the private-address check
for Firecrawl, before it for other backends), with upstream's message and a
`blocked_by_policy` `{host, rule, source}` entry. A malformed config fails open.
Tests: `web/policy.rs`, `web/tests.rs`, config parser tests. Gaps: the 30 second
policy cache (Rust re-reads per call), `fnmatch` `[seq]` classes, keyless-rescue skipping, and the vision,
browser, skills-hub and image-source consumers.


## Cron, session import, and CLI follow-through

Compared with Python Hermes at `403e21026342e4fb5856fee10926213e10b9e678`.

| Capability | Upstream reference | Evidence and scope | Change |
| --- | --- | --- | --- |
| Profile cron catch-up | `cron/missed_runs.py::job_catches_up` | Python lookup and Rust tick fixture agree on the default, explicit per-job booleans, one-shots, and grace limits. Execution ledger parity remains open. | [#140](https://github.com/tomer362/HermesAgentRust/pull/140) |
| Profile-local skill inspection | `hermes_cli/skills_hub.py::do_inspect` | `skills_inspect` verifies metadata, readable bounded preview, and local lookup. Registry lookup remains open. | [#141](https://github.com/tomer362/HermesAgentRust/pull/141) |
| Per-model reasoning | `hermes_constants.py::resolve_reasoning_config` | Config unit tests cover spelling and fallback. `provider::responses_reasoning_fields_follow_profile_effort` exercises per-model precedence on the wire. Scope is the native Responses transport. | [#142](https://github.com/tomer362/HermesAgentRust/pull/142) |
| Imported session flags | `persistence/sqlite/_schema_ddl.py` | `tests/compare_session_import.py` compares archive, auto-archive, and pin flags from Python SessionDB with Rust metadata. Native archive and pin operations remain open. | [#143](https://github.com/tomer362/HermesAgentRust/pull/143) |
| Interactive transcript export | `hermes_cli/cli_session_mixin.py::save_conversation`, `hermes_cli/session_export.py` | `slash_commands` verifies the current transcript, selected profile, and no-clobber writes. The native JSON schema, lightweight rendering, and existing redactor are narrower than the canonical Python export. | [#144](https://github.com/tomer362/HermesAgentRust/pull/144) |


## Integrated branch review

- Interactive chat retains profile-selected default tools. One-shot chat selects tools explicitly, so transport fixtures and callers that omit `--toolset` receive the original tool-free request.
- Interactive and streamed gateway dispatch honor the native `skill_manage` write policy, including staging when review is enabled. The interactive skill fixture covers staging and approval.
- A model switch recalculates model-dependent reasoning behavior. The Responses loopback fixture covers a custom provider's default model followed by an interactive model switch to a model with reasoning disabled.
- Python import loads the active transcript and leaves soft-deleted turns in the source snapshot. The differential fixture compares that transcript with Python `SessionDB.get_messages`.
- The V4A differential compares normalized ambiguity messages, including match counts and line excerpts.

## Background review

Source: `agent/background_review.py`, `agent/review_signals.py`, `agent/agent_init.py`, `agent/turn_context.py`
(`_tick_memory_nudge`), `tools/memory_tool.py` (`_background_delete_gate`), `tools/skill_manager_guards.py`,
`tools/skill_manager_scan.py`, `approval/write_approval.py`. Tests: `tests/background_review.rs`
(loopback) and `tests/background_review_followups.rs` (gateway, drop, `/model`, usage, file tools),
`hermes_config::review` and `background_review` unit tests.

- Cadence: user turns since the last memory review (`memory.nudge_interval`) and tool-calling iterations
  since the last skill review (`skills.creation_nudge_interval`), default 10, `0` off; a `memory` or
  `skill_manage` call in the turn resets its counter; a resumed session starts at prior user turns
  modulo the interval. The review is on unless `auxiliary.background_review.enabled` is false
  (upstream default on), and runs detached after an interactive chat turn and after a gateway turn (chat
  completions buffered and streamed, `/v1/runs`; one reviewer per session, kept in memory, at most 256
  sessions). One-shot runs and cron never review (upstream `skip_background_review`). The session waits up to
  60 s for one in flight when it closes. A review that comes due while one runs is dropped, as upstream's `prepare_background_review_run` does; the managed-local idle queue and the bounded requeue of preempted reviews are gaps (this port has no managed llama-server). The summary goes to stderr only; no outbound delivery.
- Model: the main route (non-streaming, own tool set), or `auxiliary.background_review` when it names a
  provider and a model, through `auxiliary::resolve` (then the 24 most recent messages replay behind a
  digest of older turns); an unresolvable route warns and falls back to the main model. The main route is read
  when a review starts: `/model` (including `--once` and its restore) and each gateway turn move it; a running
  review keeps its own.
- Usage: every model call of the fork is recorded on the parent session as a `session_model_usage` row under
  task `background_review` (never its counters or transcript), also when the review fails part-way.
- Prompts: upstream's memory, skill and combined prompts verbatim (memory-only trigger, skill-only, both).
- Tool surface: `memory` (only on a memory-triggered review), `skill_manage`, `skills_list`, `skill_view`,
  plus `read_file` / `search_files` when the parent session has them (a workspace of the fork's own, so its
  reads leave the parent's repeat-read state alone; the workspace cannot reach profile skills, so these reads
  do not satisfy the skill read-before-write guard); anything else is blocked with upstream's denial wording. 16 model calls, 300 s.
- Writes: staged with origin `background_review` under `memory.write_approval` / `skills.write_approval`;
  memory `patch`/`remove`/`replace` is staged even with the gate off (the proposal message is printed);
  `skill_manage delete` is refused (no agent-ownership ledger to verify), and `edit`/`patch`/`write_file` over
  an existing file/`remove_file` need a `skill_view` of that file in the same review. Skill writes are always
  scanned (only introduced findings block) and the scan runs again when the staged record is approved.
- Gaps: see the TODO item (`max_input_tokens`, `extra_tools`, reasoning effort, idle deferral and preempt
  requeue, curator pin/lock/ownership guards, `/refine`, notification modes).
