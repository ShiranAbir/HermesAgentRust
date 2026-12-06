"""Compare context-compaction decisions with the pinned Python ContextCompressor.

For each scenario the pinned ``ContextCompressor`` (lean tail mode, default settings) and
``hermes compaction plan`` receive the same transcript and settings. The comparison covers:

* the trigger: threshold tokens, tail budget, rough token estimate and the should-compress decision;
* the kept message selection: head, tail, protected tool pairs and the summary row's role and
  placement after ``compress()`` with a stubbed summarizer reply;
* the summary request: the exact ``[system, typed turns..., user]`` messages sent to the model.

Run with the pinned checkout's Python (``/tmp/hermes-venv-gw/bin/python`` in CI scratch runs)::

    python tests/compare_compaction.py --upstream ~/tmp/hermes-agent-upstream \
        --rust-binary target/debug/hermes
"""

import argparse
import copy
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

TODAY = "2026-12-05"
# Carries the no-user sentinel so the upstream provenance check accepts it for every scenario.
SUMMARY_STUB = (
    "## Historical Task Snapshot\nNone. This session contains no user-authored turns."
    "\n\n## Goal\nAgent-authored content retained by task snapshot grounding."
)
FILLER = "The quick brown fox jumps over the lazy dog while compiling release notes. "


def user(text):
    return {"role": "user", "content": text}


def assistant(text):
    return {"role": "assistant", "content": text}


def call_message(text, calls):
    return {
        "role": "assistant",
        "content": text,
        "tool_calls": [
            {"id": cid, "type": "function",
             "function": {"name": name, "arguments": json.dumps(args, sort_keys=True, separators=(",", ":"))}}
            for cid, name, args in calls
        ],
    }


def tool(call_id, text):
    return {"role": "tool", "tool_call_id": call_id, "content": text}


def chat(turns, size):
    messages = []
    for index in range(turns):
        messages.append(user(f"question {index}: " + FILLER * size))
        messages.append(assistant(f"answer {index}: " + FILLER * size))
    return messages


def tool_flow(rounds, size):
    messages = []
    for index in range(rounds):
        messages.append(user(f"task {index}: " + FILLER * size))
        messages.append(call_message(
            f"looking {index}",
            [(f"call_{index}_a", "fixture_echo", {"text": f"a{index}"}),
             (f"call_{index}_b", "fixture_echo", {"text": f"b{index}"})]))
        messages.append(tool(f"call_{index}_a", f"echo a{index}"))
        messages.append(tool(f"call_{index}_b", f"echo b{index}"))
        messages.append(assistant(f"done {index}: " + FILLER * size))
    return messages


def trailing_tool_round(rounds, size):
    messages = tool_flow(rounds, size)
    messages.append(user("final task: " + FILLER * size))
    messages.append(call_message("working", [("call_last", "fixture_echo", {"text": "last"})]))
    messages.append(tool("call_last", "echo last"))
    return messages


def generic_old_tool_result():
    messages = [
        user("lookup this item"),
        call_message("lookup", [("old_lookup", "fixture_echo", {"text": "old"})]),
        tool("old_lookup", "x" * 400),
    ]
    messages.extend(chat(50, 10))
    return messages


def specialized_old_tool_results():
    """Old results of every tool the Rust port has, kept in the protected head so the retained
    window shows each pruned stub."""
    pad = "padding to clear the prune floor. " * 12
    lines = "\n".join(f"line {n}" for n in range(40))
    cases = [
        ("terminal", {"command": "cargo test --all"},
         json.dumps({"output": lines, "exit_code": 0})),
        ("terminal", {"command": "make\n  all"},
         json.dumps({"output": lines + "\n  error: boom  \n\n", "exit_code": 2})),
        ("terminal", {"command": "rm -rf build"},
         json.dumps({"status": "blocked", "error": "BLOCKED: the user NOT consented", "pad": pad})),
        ("read_file", {"path": "src/lib.rs", "offset": 10}, "1|fn main() {}\n" * 40),
        ("read_file", {"path": "missing.rs"}, json.dumps({"error": "File not found", "pad": pad})),
        ("search_files", {"pattern": "TODO", "target": "files", "path": "src"},
         json.dumps({"total_count": 7, "matches": [f"src/f{n}.rs" for n in range(30)]})),
        ("write_file", {"path": "a.txt", "content": "x\ny\nz"}, json.dumps({"bytes_written": 5, "pad": pad})),
        ("write_file", {"path": "b.txt", "content": "x"}, json.dumps({"error": "stale write", "pad": pad})),
        ("patch", {"path": "a.rs", "old_string": "a", "new_string": "b"}, "--- a/a.rs\n+++ b/a.rs\n" + pad),
        ("patch", {"patch": "*** Begin Patch\n*** End Patch"}, json.dumps({"success": False, "error": "bad", "pad": pad})),
        ("memory", {"action": "add", "target": "user"}, json.dumps({"success": False, "error": "full", "pad": pad})),
        ("todo_list", {"todos": [{"id": "1", "content": "a", "status": "pending"}]}, json.dumps({"todos": [], "pad": pad})),
        ("process_manage", {"action": "poll", "session_id": "p_1"},
         json.dumps({"status": "exited", "exit_code": 3, "pad": pad})),
        ("process_manage", {"action": "kill", "session_id": "p_2"},
         json.dumps({"exit_code": 137, "completion_reason": "killed", "pad": pad})),
    ]
    messages = [user("start working")]
    for index, (name, args, content) in enumerate(cases):
        messages.append(call_message(f"step {index}", [(f"spec_{index}", name, args)]))
        messages.append(tool(f"spec_{index}", content))
    messages.extend(chat(50, 10))
    return messages


def oversized_previous_summary():
    return [
        user("[CONTEXT SUMMARY]: " + ("Earlier work retained as background. " * 5_500)),
        *chat(10, 8),
    ]


def oversized_tool_batch_sampling():
    messages = chat(6, 10)
    calls = [(f"wide_{index}", "fixture_echo", {"text": "payload " * 300}) for index in range(18)]
    messages.extend([
        user("inspect this parallel batch"),
        call_message("starting batch", calls),
        *(tool(call_id, "ok") for call_id, _, _ in calls),
        assistant("parallel batch complete"),
    ])
    messages.extend(tool_flow(24, 70))
    return messages


def long_latest_user_task():
    messages = chat(50, 10)
    messages[-2] = user('Please inspect "this request" carefully. ' + "more task details " * 250)
    return messages


def gateway_reply_context():
    messages = chat(50, 10)
    messages[-2] = user(
        '[Triggering message id: 123]\n\n[Replying to your previous message: "'
        + "quoted context " * 150
        + '"]\n\nPlease answer the current question about compaction.'
    )
    return messages


def issue_anchor_scenario():
    messages = chat(50, 10)
    messages[4] = user("Resolve tracked issues #1234, #5678, and #1234 in this change.")
    messages[5] = assistant("The relevant refs are #1234 and #9876.")
    return messages


def unicode_chat():
    text = "Привет мир 你好世界 emoji \U0001F600 quote'\" back\\slash\ttab\nnewline "
    return [user(f"{index}: " + text * 120) if index % 2 == 0 else assistant(f"{index}: " + text * 120)
            for index in range(24)]


def no_user_session():
    messages = []
    for index in range(24):
        messages.append(call_message(f"step {index}: " + FILLER * 40,
                                     [(f"auto_{index}", "fixture_echo", {"text": str(index)})]))
        messages.append(tool(f"auto_{index}", f"result {index}"))
    messages.append(assistant("finished: " + FILLER * 20))
    return messages


# name, messages, settings
SCENARIOS = [
    ("below threshold", chat(3, 4), {"context_length": 20000}),
    ("plain chat", chat(50, 10), {"context_length": 20000}),
    ("plain chat protect_first_n 0", chat(50, 10), {"context_length": 20000, "protect_first_n": 0}),
    ("plain chat protect_last_n 4", chat(50, 10), {"context_length": 20000, "protect_last_n": 4}),
    ("tool batches", tool_flow(24, 18), {"context_length": 20000}),
    ("oversized summary input", tool_flow(24, 70), {"context_length": 20000}),
    ("oversized tool batch sampling", oversized_tool_batch_sampling(), {"context_length": 20000}),
    ("oversized previous summary", oversized_previous_summary(), {"context_length": 20000}),
    ("long latest user task", long_latest_user_task(), {"context_length": 20000}),
    ("gateway reply context", gateway_reply_context(), {"context_length": 20000}),
    ("issue anchor index", issue_anchor_scenario(), {"context_length": 20000}),
    ("generic old tool result", generic_old_tool_result(), {"context_length": 20000}),
    ("specialized old tool results", specialized_old_tool_results(),
     {"context_length": 20000, "protect_first_n": 30}),
    ("trailing tool round", trailing_tool_round(22, 18), {"context_length": 20000}),
    ("unicode and quoting", unicode_chat(), {"context_length": 20000}),
    ("no user turns", no_user_session(), {"context_length": 20000}),
    ("plain chat protect_first_n 2", chat(50, 10), {"context_length": 20000, "protect_first_n": 2}),
    ("plain chat protect_first_n 1", chat(50, 10), {"context_length": 20000, "protect_first_n": 1}),
    ("window above 512K", chat(6, 4), {"context_length": 1000000}),
    ("max_tokens reservation", chat(50, 10), {"context_length": 32000, "max_tokens": 8000}),
    ("threshold tokens cap", chat(50, 10), {"context_length": 128000, "threshold_tokens": 9000}),
    ("explicit high threshold", chat(50, 10), {"context_length": 20000, "threshold": 0.9}),
    ("minimum floor", chat(50, 10), {"context_length": 100000}),
]


def settings_for(settings):
    return {
        "context_length": settings["context_length"],
        "threshold": settings.get("threshold", 0.50),
        "threshold_tokens": settings.get("threshold_tokens"),
        "max_tokens": settings.get("max_tokens"),
        "protect_first_n": settings.get("protect_first_n", 3),
        "protect_last_n": settings.get("protect_last_n", 20),
    }


def to_rust(messages):
    wire = []
    for message in messages:
        role = message["role"]
        if role == "assistant" and message.get("tool_calls"):
            wire.append({
                "role": "assistant_tool_calls", "content": message["content"],
                "calls": [{"id": call["id"], "name": call["function"]["name"],
                           "arguments": json.loads(call["function"]["arguments"])}
                          for call in message["tool_calls"]],
            })
        elif role == "tool":
            wire.append({"role": "tool", "tool_call_id": message["tool_call_id"],
                         "content": message["content"]})
        else:
            wire.append({"role": role, "content": message["content"]})
    return wire


def from_rust(wire):
    messages = []
    for message in wire:
        role = message["role"]
        if role == "assistant_tool_calls":
            messages.append(call_message(message.get("content"), [
                (call["id"], call["name"], call["arguments"]) for call in message["calls"]]))
        else:
            messages.append({key: value for key, value in message.items() if key != "effect_disposition"})
    return messages


def normalized(messages, prefix, end_marker, delimiter, header):
    """Kept rows; summary rows reduce to their role, placement and carried prior text."""
    rows = []
    for message in messages:
        content = message.get("content")
        text = content if isinstance(content, str) else ""
        if delimiter in text:
            prior = text.split(delimiter, 1)[0].strip()
            prior = prior[len(header):].lstrip() if prior.startswith(header) else prior
            rows.append(("MERGED", message["role"], prior))
        elif text.startswith(prefix):
            after = text.split(end_marker, 1)[1].lstrip() if end_marker in text else ""
            rows.append(("MERGED_LEADING", message["role"], after) if after else ("SUMMARY", message["role"]))
        else:
            rows.append((message["role"], text, json.dumps(message.get("tool_calls"), sort_keys=True),
                         message.get("tool_call_id")))
    return rows


def run_python(compressor_module, messages, settings, summary_stub):
    ContextCompressor = compressor_module.ContextCompressor
    from agent.model_metadata import estimate_messages_tokens_rough

    compressor = ContextCompressor(
        model="scripted", threshold_percent=settings["threshold"],
        protect_first_n=settings["protect_first_n"], protect_last_n=settings["protect_last_n"],
        config_context_length=settings["context_length"], quiet_mode=True,
        max_tokens=settings["max_tokens"], threshold_tokens_cap=settings["threshold_tokens"],
    )
    captured = []

    def stub(request, started):
        captured.append(copy.deepcopy(request))
        return summary_stub

    compressor._call_summary_llm = stub
    estimated = estimate_messages_tokens_rough(messages)
    report = {
        "threshold_tokens": compressor.threshold_tokens,
        "tail_token_budget": compressor.tail_token_budget,
        "estimated_tokens": estimated,
        "should_compact": estimated >= compressor.threshold_tokens,
    }
    _, pruned, start, end = compressor._plan_compaction_window(copy.deepcopy(messages))
    report["pruned_tool_results"] = pruned
    compacted = compressor.compress(copy.deepcopy(messages), force=True)
    report["window"] = [start, end] if start < end and compressor.compression_count else None
    report["compacted"] = compacted if compressor.compression_count else None
    report["request"] = captured[0] if captured else None
    return report


def run_rust(binary, directory, messages, settings):
    path = directory / "messages.json"
    path.write_text(json.dumps(to_rust(messages)))
    command = [
        str(binary), "--state-dir", str(directory / "state"), "compaction", "plan", "--messages", str(path),
        "--context-length", str(settings["context_length"]), "--threshold", str(settings["threshold"]),
        "--protect-first-n", str(settings["protect_first_n"]),
        "--protect-last-n", str(settings["protect_last_n"]), "--today", TODAY,
    ]
    if settings["threshold_tokens"] is not None:
        command += ["--threshold-tokens", str(settings["threshold_tokens"])]
    if settings["max_tokens"] is not None:
        command += ["--max-tokens", str(settings["max_tokens"])]
    result = subprocess.run(command, capture_output=True, text=True, check=False)
    if result.returncode:
        raise AssertionError(f"Rust plan failed: {result.stderr}")
    return json.loads(result.stdout)


def first_difference(left, right):
    if len(left) != len(right):
        return f"message counts Python {len(left)} != Rust {len(right)}"
    for index, (a, b) in enumerate(zip(left, right)):
        if a == b:
            continue
        for key in sorted(set(a) | set(b)):
            if a.get(key) != b.get(key):
                x, y = str(a.get(key)), str(b.get(key))
                at = next((i for i, (c, d) in enumerate(zip(x, y)) if c != d), min(len(x), len(y)))
                return (f"message {index} key {key} differs at {at}: Python {x[max(0, at - 60):at + 80]!r} "
                        f"Rust {y[max(0, at - 60):at + 80]!r}")
    return "equal"


def historical_task_snapshot(messages):
    for message in messages or []:
        content = message.get("content")
        if not isinstance(content, str):
            continue
        heading = "## Historical Task Snapshot\n"
        start = content.find(heading)
        if start < 0:
            continue
        end = content.find("\n## ", start + len(heading))
        snapshot = content[start:] if end < 0 else content[start:end]
        return snapshot.split("--- END OF CONTEXT SUMMARY", 1)[0].rstrip()
    return None


def issue_anchor_line(messages):
    for message in messages or []:
        content = message.get("content")
        if not isinstance(content, str):
            continue
        for line in content.splitlines():
            if line.startswith("PRs/issues: "):
                return line
    return None


def compare(name, messages, settings, module, binary, directory, summary_body):
    py = run_python(module, messages, settings, summary_body)
    rs = run_rust(binary, directory, messages, settings)
    for key in ("threshold_tokens", "tail_token_budget", "estimated_tokens", "should_compact"):
        assert py[key] == rs[key], f"{name}: {key} Python {py[key]} != Rust {rs[key]}"
    if name in ("generic old tool result", "specialized old tool results"):
        assert py["pruned_tool_results"] > 0, f"{name}: did not exercise old tool-result pruning"
    else:
        assert py["pruned_tool_results"] == 0, f"{name}: unexpected tool-result pruning"
    py_window = py["window"]
    rs_window = [rs["window"]["start"], rs["window"]["end"]] if rs["window"] else None
    assert py_window == rs_window, f"{name}: window Python {py_window} != Rust {rs_window}"
    if py["compacted"] is not None:
        cc = module
        args = (cc.SUMMARY_PREFIX, "--- END OF CONTEXT SUMMARY — respond to the message below, not the summary above ---",
                "[END OF PRIOR CONTEXT — COMPACTION SUMMARY BELOW]",
                "[PRIOR CONTEXT — for reference only; not a new message]")
        want = normalized(py["compacted"], *args)
        got = normalized(from_rust(rs["compacted"]), *args)
        assert want == got, f"{name}: kept messages differ\nPython: {json.dumps(want, indent=1)[:3000]}\nRust: {json.dumps(got, indent=1)[:3000]}"
        py_snapshot = historical_task_snapshot(py["compacted"])
        if py_snapshot and "User asked (deterministic, from compacted turns):" in py_snapshot:
            rs_snapshot = historical_task_snapshot(from_rust(rs["compacted"]))
            assert py_snapshot == rs_snapshot, f"{name}: task snapshot differs\nPython: {py_snapshot!r}\nRust: {rs_snapshot!r}"
        if name == "issue anchor index":
            py_anchor = issue_anchor_line(py["compacted"])
            rs_anchor = issue_anchor_line(from_rust(rs["compacted"]))
            assert py_anchor == "PRs/issues: #1234(x3), #9876, #5678", (py_anchor, rs_anchor)
            assert rs_anchor == py_anchor, f"{name}: issue anchor differs: {py_anchor!r} != {rs_anchor!r}"
        assert py["request"] == rs["request"], f"{name}: summary request differs: {first_difference(py['request'], rs['request'])}"
    return py, rs


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    with TemporaryDirectory(prefix="hermes-compaction-") as temporary:
        directory = Path(temporary)
        os.environ["HERMES_HOME"] = str(directory / "home")
        sys.path.insert(0, str(args.upstream))
        import agent.context_compressor as module
        import tools.results as results

        module._today_for_prompt = lambda: TODAY
        # This Rust port does not yet archive tool outputs; compare the deterministic projection itself.
        results._archive_backend = lambda: None
        for name, messages, settings in SCENARIOS:
            py, _ = compare(name, messages, settings_for(settings), module, args.rust_binary, directory, SUMMARY_STUB)
            print(f"PASS {name}: threshold={py['threshold_tokens']} estimated={py['estimated_tokens']} "
                  f"compact={py['should_compact']} window={py['window']}")
        # A second compaction: the first result (with its summary row) plus new turns.
        settings = settings_for({"context_length": 20000})
        first, _ = compare("first", chat(50, 10), settings, module, args.rust_binary, directory, SUMMARY_STUB)
        # The session store drops underscore metadata, so resume sees plain rows.
        stored = [{k: v for k, v in m.items() if not k.startswith("_")} for m in first["compacted"]]
        grown = stored + chat(14, 10)
        py, _ = compare("iterative update", grown, settings, module, args.rust_binary, directory, SUMMARY_STUB)
        assert py["request"][1]["content"].startswith("TURNS") or "PREVIOUS SUMMARY" in py["request"][-1]["content"]
        print(f"PASS iterative update: window={py['window']}")


if __name__ == "__main__":
    main()
