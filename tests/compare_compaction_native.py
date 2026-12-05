"""Compare the Anthropic Messages and Responses summary request bodies with the pinned upstream.

For each `compare_compaction.py` scenario that compacts, `hermes compaction plan --wire-api`
prints the body its adapter would send for the summarizer request. The same chat-shaped request
goes through upstream's `build_anthropic_kwargs` (the `_AnthropicCompletionsAdapter` path with
`max_tokens=None`) and `_CodexCompletionsAdapter._build_responses_kwargs`; the bodies must match
except for fields Rust does not send yet (`prompt_cache_key`, Hermes-internal underscore keys).

    python tests/compare_compaction_native.py --upstream <hermes-agent> --rust-binary target/debug/hermes
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare_compaction as base  # noqa: E402

ANTHROPIC_MODELS = ["claude-sonnet-4-6", "claude-3-5-haiku-latest", "claude-fable-1", "unlisted-model"]
RESPONSES_MODEL = "gpt-5"


class Client:
    base_url = "http://127.0.0.1:9/v1"


def rust_plan(binary, directory, messages, settings, api, model):
    path = directory / "messages.json"
    path.write_text(json.dumps(base.to_rust(messages)))
    command = [
        str(binary), "--state-dir", str(directory / "state"), "compaction", "plan", "--messages", str(path),
        "--context-length", str(settings["context_length"]), "--threshold", str(settings["threshold"]),
        "--protect-first-n", str(settings["protect_first_n"]),
        "--protect-last-n", str(settings["protect_last_n"]), "--today", base.TODAY,
        "--wire-api", api, "--wire-model", model,
    ]
    if settings["threshold_tokens"] is not None:
        command += ["--threshold-tokens", str(settings["threshold_tokens"])]
    if settings["max_tokens"] is not None:
        command += ["--max-tokens", str(settings["max_tokens"])]
    result = subprocess.run(command, capture_output=True, text=True, check=False)
    if result.returncode:
        raise AssertionError(f"Rust plan failed: {result.stderr}")
    return json.loads(result.stdout)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    with TemporaryDirectory(prefix="hermes-compaction-native-") as temporary:
        directory = Path(temporary)
        os.environ["HERMES_HOME"] = str(directory / "home")
        sys.path.insert(0, str(args.upstream))
        from agent.anthropic_adapter import build_anthropic_kwargs
        from agent.auxiliary_client import _CodexCompletionsAdapter

        checked = 0
        for name, messages, settings in base.SCENARIOS:
            settings = base.settings_for(settings)
            plan = rust_plan(args.rust_binary, directory, messages, settings, "codex_responses", RESPONSES_MODEL)
            request = plan["request"]
            if request is None:
                continue
            adapter = _CodexCompletionsAdapter(Client(), RESPONSES_MODEL)
            expected, _, _ = adapter._build_responses_kwargs({"model": RESPONSES_MODEL, "messages": request})
            for key in ("prompt_cache_key", "_issuer_kind", "_wire_aliases"):
                expected.pop(key, None)
            assert plan["wire_body"] == expected, f"{name}: Responses body differs\n{plan['wire_body']}\n{expected}"
            for model in ANTHROPIC_MODELS:
                plan = rust_plan(args.rust_binary, directory, messages, settings, "anthropic_messages", model)
                expected = build_anthropic_kwargs(
                    model=model, messages=request, tools=None, max_tokens=None, reasoning_config=None,
                    is_oauth=False, base_url=None,
                )
                if plan["wire_body"] != expected:
                    got = plan["wire_body"]["messages"]
                    want = expected["messages"]
                    index = next((i for i, (a, b) in enumerate(zip(got, want)) if a != b), min(len(got), len(want)))
                    raise AssertionError(
                        f"{name} {model}: Anthropic body differs at message {index} "
                        f"(counts {len(got)}/{len(want)}): Rust {got[index:index + 2]} Python {want[index:index + 2]}")
            checked += 1
            print(f"PASS {name}")
        assert checked >= 8, "too few compacting scenarios"


if __name__ == "__main__":
    main()
