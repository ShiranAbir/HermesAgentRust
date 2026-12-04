"""Compare Anthropic requests and results with the pinned transport."""

import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from threading import Thread

from compare_profile_selection import run
from compare_scripted_turn import UPSTREAM, check_equal
from compare_write_file import reference_env

MODEL = "claude-3-5-haiku-20241022"
TOOL_REPLY = {
    "stop_reason": "tool_use",
    "content": [
        {"type": "text", "text": "I will check twice."},
        {"type": "tool_use", "id": "toolu_one", "name": "fixture_echo", "input": {"text": "first"}},
        {"type": "tool_use", "id": "toolu_two", "name": "fixture_echo", "input": {"text": "second"}},
    ],
}
TEXT_REPLY = {
    "stop_reason": "end_turn",
    "content": [{"type": "text", "text": "Hello"}, {"type": "text", "text": "there."}],
}
REFERENCE = """
import concurrent.futures.thread
import json
import sys
from types import SimpleNamespace
from agent.transports.anthropic import AnthropicTransport
model, tool_reply, text_reply = json.loads(sys.argv[1])
if len(sys.argv) > 2:
    from hermes_cli.config_model_section import _normalize_root_model_keys
    from hermes_cli.runtime_provider import _parse_api_mode
    config = _normalize_root_model_keys(json.loads(sys.argv[2]))["model"]
    assert config["default"] == model
    assert _parse_api_mode(config["api_mode"]) == "anthropic_messages"
transport = AnthropicTransport()
tools = [{"type": "function", "function": {
    "name": "fixture_echo", "description": "Return the supplied text unchanged.",
    "parameters": {"type": "object", "properties": {"text": {"type": "string"}},
                   "required": ["text"], "additionalProperties": False},
}}]
def response(reply):
    return SimpleNamespace(stop_reason=reply["stop_reason"],
                           content=[SimpleNamespace(**block) for block in reply["content"]])
history = [{"role": "user", "content": "Hi"}]
initial = transport.build_kwargs(model, history, tools, max_tokens=None)
normalized = transport.normalize_response(response(tool_reply))
history.append({"role": "assistant", "content": normalized.content, "tool_calls": [
    {"id": call.id, "type": "function",
     "function": {"name": call.name, "arguments": call.arguments}}
    for call in normalized.tool_calls
]})
history.extend({"role": "tool", "tool_call_id": call.id, "content": json.loads(call.arguments)["text"]}
               for call in normalized.tool_calls)
followup = transport.build_kwargs(model, history, tools, max_tokens=None)
answer = transport.normalize_response(response(text_reply)).content
print(json.dumps({"requests": [initial, followup], "answer": answer}))
"""


def stream_frames(reply):
    yield {"type": "message_start", "message": {"role": "assistant", "content": []}}
    yield {"type": "ping"}
    for index, block in enumerate(reply["content"]):
        if block["type"] == "text":
            initial = dict(block, text="")
            fragments = [{"type": "text_delta", "text": block["text"]}]
        else:
            initial = dict(block, input={})
            serialized = json.dumps(block["input"])
            midpoint = len(serialized) // 2
            fragments = [{"type": "input_json_delta", "partial_json": part}
                         for part in (serialized[:midpoint], serialized[midpoint:])]
        yield {"type": "content_block_start", "index": index, "content_block": initial}
        for fragment in fragments:
            yield {"type": "content_block_delta", "index": index, "delta": fragment}
        yield {"type": "content_block_stop", "index": index}
    yield {"type": "message_delta", "delta": {"stop_reason": reply["stop_reason"]}}
    yield {"type": "message_stop"}


def compare(upstream, binary, root, stream, from_profile):
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):
            check_equal("native request endpoint", self.path, "/v1/messages")
            check_equal("API version", self.headers["anthropic-version"], "2023-06-01")
            check_equal("API key header", self.headers["x-api-key"], "test-only-key")
            body = json.loads(self.rfile.read(int(self.headers["content-length"])))
            reply = (TOOL_REPLY, TEXT_REPLY)[len(requests)]
            requests.append(body)
            if stream:
                payload = "".join(f"event: {frame['type']}\ndata: {json.dumps(frame)}\n\n"
                                  for frame in stream_frames(reply)).encode()
            else:
                payload = json.dumps({"role": "assistant", **reply}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream" if stream else "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def log_message(self, *_):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = Thread(target=server.serve_forever)
        thread.start()
        try:
            base_url = f"http://127.0.0.1:{server.server_port}/v1/"
            state = root / "rust"
            config = {"model": {"name": {"model": MODEL}, "api_base": base_url, "api_mode": "anthropic"}}
            if from_profile:
                state.mkdir()
                (state / "config.yaml").write_text(json.dumps(config), encoding="utf-8")
                selection = []
            else:
                selection = ["--model", MODEL, "--base-url", base_url, "--api-mode", "anthropic_messages"]
            env = {key: os.environ[key] for key in ("PATH", "SYSTEMROOT") if key in os.environ}
            # The custom loopback endpoint must use its explicit Hermes key even
            # when an unrelated standard Anthropic key is present in the process.
            env["ANTHROPIC_API_KEY"] = "ambient-unrelated-test-key"
            env["HERMES_ANTHROPIC_MESSAGES_API_KEY"] = "test-only-key"
            output = run(binary, "--state-dir", state, "chat", "-q", "Hi",
                         *selection, "--fixture-tools", "--json",
                         *(["--stream"] if stream else []), env=env)
        finally:
            server.shutdown()
            thread.join()
    expected = json.loads(run(sys.executable, "-c", REFERENCE, json.dumps([MODEL, TOOL_REPLY, TEXT_REPLY]),
                              *([json.dumps(config)] if from_profile else []),
                              cwd=upstream, env=reference_env(root)))
    if stream:
        for request in expected["requests"]:
            request["stream"] = True
    check_equal("requests", requests, expected["requests"])
    check_equal("committed reply", json.loads(output.splitlines()[-1])["response"], expected["answer"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    parser.add_argument("--stream", action="store_true")
    parser.add_argument("--from-profile", action="store_true")
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    binary = args.rust_binary.resolve(strict=True)
    check_equal("upstream HEAD", run("git", "-C", upstream, "rev-parse", "HEAD"), UPSTREAM)
    with TemporaryDirectory(prefix="hermes-anthropic-parity-") as directory:
        compare(upstream, binary, Path(directory).resolve(), args.stream, args.from_profile)
    mode = "Streamed" if args.stream else "Buffered"
    print(f"{mode} Anthropic request, tool replay, and reply agree with pinned Python Hermes.")


if __name__ == "__main__":
    main()
