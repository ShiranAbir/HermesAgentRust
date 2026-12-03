"""Compare Rust and the upstream agent against the same loopback provider."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from unittest.mock import patch

from compare_scripted_turn import UPSTREAM, check_equal


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    parser.add_argument("--stream", action="store_true")
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    check_equal("upstream HEAD", subprocess.check_output(
        ["git", "-C", str(upstream), "rev-parse", "HEAD"], text=True,
    ).strip(), UPSTREAM)
    binary = args.rust_binary.resolve(strict=True)
    sys.path.insert(0, str(upstream))
    env = {name: os.environ[name] for name in ("PATH", "SYSTEMROOT") if name in os.environ}

    with TemporaryDirectory(prefix="hermes-provider-parity-") as directory:
        root = Path(directory)
        home = root / "python"
        home.mkdir()
        env.update(HERMES_HOME=str(home), HOME=str(home), USERPROFILE=str(home),
                   OPENAI_API_KEY="sk-fake-e2e", HERMES_CHAT_COMPLETIONS_API_KEY="sk-fake-e2e")
        with patch.dict(os.environ, env, clear=True):
            from tests.e2e.core.history._helpers import (
                InProcessSession, NO_BACKGROUND_REVIEW, OFFLINE_CONFIG,
            )
            from tests.fakes.fake_llm_provider import FakeLLMServer, Text, write_hermes_home

            questions = ["First question.", "Follow-up."]
            answers = ["First answer.", "Second answer."]
            def answer(record):
                messages = record["body"]["messages"]
                prompt = next((m["content"] for m in reversed(messages) if m["role"] == "user"), "")
                return Text(dict(zip(questions, answers)).get(prompt, "auxiliary"))

            with FakeLLMServer(answer, aux=answer, api_key="sk-fake-e2e") as server:
                write_hermes_home(home, server.base_url,
                                  extra_config=OFFLINE_CONFIG + NO_BACKGROUND_REVIEW)
                python = InProcessSession(server.base_url, home, "provider-parity")
                try:
                    results = [python.turn(query)["final_response"] for query in questions]
                finally:
                    python.close()

                requests_before_rust = len(server.requests)
                session = []
                for query, expected in zip(questions, results, strict=True):
                    output = subprocess.check_output([
                        str(binary), "--state-dir", str(root / "rust"), "chat", "-q", query,
                        "--model", "fake-model", "--base-url", server.base_url + "/", "--json",
                        *session, *(["--stream"] if args.stream else []),
                    ], text=True, timeout=30)
                    event = json.loads(output.splitlines()[-1])
                    check_equal("committed answer", event["response"], expected)
                    session = ["--resume", event["session_id"]]

                rust = server.requests[requests_before_rust:]
                def conversation(record):
                    return [(msg["role"], msg["content"]) for msg in record["body"]["messages"]
                            if msg["role"] in {"user", "assistant"}]

                python_requests = [req for req in server.requests[:requests_before_rust]
                                   if req["kind"] == "main" and req["body"].get("model") == "fake-model"
                                   and conversation(req)[-1:] in [[("user", q)] for q in questions]]
                check_equal("Rust request count", len(rust), 2)

                check_equal("Python request count", len(python_requests), 2)

                for expected, actual in zip(python_requests, rust, strict=True):
                    check_equal("provider path", actual["path"], "/v1/chat/completions")
                    check_equal("provider auth", actual["auth"], "Bearer sk-fake-e2e")
                    check_equal("request stream flag", actual["body"]["stream"], args.stream)
                    check_equal("tool declarations absent", "tools" in actual["body"], False)
                    check_equal("model request conversation", conversation(actual), conversation(expected))
                check_equal("resumed history", conversation(rust[-1]), [
                    ("user", questions[0]), ("assistant", answers[0]), ("user", questions[1]),
                ])
    print("OpenAI-compatible text turns and resume agree with pinned Python upstream.")


if __name__ == "__main__":
    main()
