"""Compare buffered Responses input, output normalization, and tool replay to pinned Hermes."""

import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Thread

from compare_scripted_turn import UPSTREAM, check_equal

MODEL = "test-responses-model"
TOOL = {"type": "function", "function": {
    "name": "fixture_echo", "description": "Return the supplied text unchanged.",
    "parameters": {"type": "object", "properties": {"text": {"type": "string"}},
                   "required": ["text"], "additionalProperties": False},
}}

REFERENCE = r'''
import json, sys
from types import SimpleNamespace
from agent.transports.codex import ResponsesApiTransport
model, tool = json.loads(sys.argv[1])
t = ResponsesApiTransport()
tools = [tool]
messages = [{"role": "user", "content": "Hi"}]
first_input = t.convert_messages(messages)
first_tools = t.convert_tools(tools)
response = SimpleNamespace(status="completed", output=[
    SimpleNamespace(type="message", role="assistant", status="completed", phase=None,
                    content=[SimpleNamespace(type="output_text", text="Checking first.", refusal=None)]),
    SimpleNamespace(type="function_call", status="completed", id="fc_first", call_id="call_first",
                    name="fixture_echo", arguments='{"text":"Echo result"}'),
], output_text=None, error=None)
normalized = t.normalize_response(response)
assert normalized.finish_reason == "tool_calls"
messages.append({"role": "assistant", "content": normalized.content, "tool_calls": [
    {"id": call.id, "type": "function", "function": {"name": call.name, "arguments": call.arguments}}
    for call in normalized.tool_calls
]})
messages.extend({"role": "tool", "tool_call_id": call.id, "content": "Echo result"}
               for call in normalized.tool_calls)
second_input = t.convert_messages(messages)
print(json.dumps({"inputs": [first_input, second_input], "tools": first_tools,
                  "answer": t.normalize_response(SimpleNamespace(status="completed", output=[
                      SimpleNamespace(type="message", role="assistant", status="completed", phase=None,
                                      content=[SimpleNamespace(type="output_text", text="Done.", refusal=None)])
                  ], output_text=None, error=None)).content}))
'''


def compare(upstream: Path, binary: Path, root: Path):
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):
            check_equal("Responses endpoint", self.path, "/v1/responses")
            request = json.loads(self.rfile.read(int(self.headers["content-length"])))
            requests.append(request)
            if len(requests) == 1:
                response = {"status": "completed", "output": [
                    {"type": "message", "role": "assistant", "status": "completed", "content": [
                        {"type": "output_text", "text": "Checking first."}]},
                    {"type": "function_call", "status": "completed", "id": "fc_first",
                     "call_id": "call_first", "name": "fixture_echo", "arguments": '{"text":"Echo result"}'},
                ]}
            else:
                response = {"status": "completed", "output": [{"type": "message", "role": "assistant",
                    "status": "completed", "content": [{"type": "output_text", "text": "Done."}]}]}
            payload = json.dumps(response).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def log_message(self, *_):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = Thread(target=server.serve_forever)
        thread.start()
        try:
            base = f"http://127.0.0.1:{server.server_port}/v1"
            env = {key: os.environ[key] for key in ("PATH", "SYSTEMROOT") if key in os.environ}
            env["OPENAI_API_KEY"] = "ambient-key-must-not-win"
            env["HERMES_RESPONSES_API_KEY"] = "test-only-key"
            result = subprocess.run([str(binary), "--state-dir", str(root / "rust"), "chat", "-q", "Hi",
                "--model", MODEL, "--base-url", base, "--api-mode", "codex_responses", "--fixture-tools", "--json"],
                env=env, text=True, capture_output=True, check=True)
        finally:
            server.shutdown()
            thread.join()

    sys.path.insert(0, str(upstream))
    expected = json.loads(subprocess.check_output([sys.executable, "-c", REFERENCE,
        json.dumps([MODEL, TOOL])], cwd=upstream, text=True))
    check_equal("Responses input replay", [request["input"] for request in requests], expected["inputs"])
    check_equal("Responses function schemas", requests[0]["tools"], expected["tools"])
    check_equal("committed response", json.loads(result.stdout.splitlines()[-1])["response"], expected["answer"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    binary = args.rust_binary.resolve(strict=True)
    check_equal("upstream HEAD", subprocess.check_output(["git", "-C", str(upstream), "rev-parse", "HEAD"], text=True).strip(), UPSTREAM)
    with TemporaryDirectory(prefix="hermes-responses-parity-") as directory:
        compare(upstream, binary, Path(directory).resolve())
    print("Buffered Responses text, preamble, function output replay, and schemas agree with pinned Python Hermes.")


if __name__ == "__main__":
    main()
