"""Compare selected-profile turn-budget resolution with the pinned Python helper."""

import argparse
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory


CASES = [
    ("nested wins", {"agent": {"max_turns": 2}, "max_turns": 1}, None),
    ("legacy root", {"max_turns": 1}, None),
    ("float truncation", {"agent": {"max_turns": 2.9}}, None),
    ("numeric string", {"agent": {"max_turns": "2.9"}}, None),
    ("unlimited spelling", {"agent": {"max_turns": "infinity"}}, None),
    ("invalid defaults unlimited", {"agent": {"max_turns": "oops"}}, None),
    ("explicit null defaults unlimited", {"agent": {"max_turns": None}, "max_turns": 1}, None),
    ("boolean defaults unlimited", {"agent": {"max_turns": True}}, None),
    ("CLI override", {"agent": {"max_turns": 1}}, 2),
]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    sys.path.insert(0, str(args.upstream))
    from hermes_cli.config import TURN_LIMIT_UNLIMITED, resolve_turn_limit

    with TemporaryDirectory(prefix="hermes-turn-budget-") as temporary:
        root = Path(temporary)
        fixture = root / "replies.json"
        fixture.write_text(json.dumps([
            {"reply": {"type": "tool_calls", "calls": [
                {"id": "c1", "name": "fixture_echo", "arguments": {"text": "hello"}}
            ]}},
            {"reply": {"type": "text", "chunks": ["done"]}},
        ]))
        for index, (name, config, override) in enumerate(CASES):
            state = root / f"case-{index}" / "state"
            state.mkdir(parents=True)
            (state / "config.yaml").write_text(json.dumps(config))
            agent = config.get("agent", {})
            selected = agent["max_turns"] if "max_turns" in agent else config.get("max_turns")
            limit = resolve_turn_limit(selected)
            expected = override is not None and override > 0 or limit >= 2 or limit == TURN_LIMIT_UNLIMITED
            command = [str(args.rust_binary), "--state-dir", str(state), "chat", "-q", "hello",
                       "--fixture", str(fixture)]
            if override is not None:
                command.extend(["--max-turns", str(override)])
            result = subprocess.run(command, capture_output=True, text=True)
            actual = result.returncode == 0
            if actual != expected:
                raise AssertionError(f"{name}: Python expected success={expected}, Rust got {actual}; "
                                     f"stderr={result.stderr}")
            print(f"PASS {name}: success={actual}")


if __name__ == "__main__":
    main()
