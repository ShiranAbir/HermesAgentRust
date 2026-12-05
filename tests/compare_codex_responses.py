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
SOUL = "Respond as a concise field researcher."

REFERENCE = r'''
import json, sys
from types import SimpleNamespace
from agent.transports.codex import ResponsesApiTransport
model, tool, soul = json.loads(sys.argv[1])
t = ResponsesApiTransport()
tools = [tool]
messages = ([{"role": "system", "content": soul}] if soul else [])
messages.append({"role": "user", "content": "Hi"})
def request_for(messages):
    return t.build_kwargs(model, messages, tools, base_url="https://api.openai.com/v1", session_id="soul-parity")
first = request_for(messages)
first_tools = t.convert_tools(tools)
def reasoning(item_id, blob, summary):
    return SimpleNamespace(type="reasoning", id=item_id, status=None, encrypted_content=blob,
                           summary=[SimpleNamespace(type="summary_text", text=text) for text in summary])
response = SimpleNamespace(status="completed", output=[
    reasoning("rs_1", "blob-one", ["plan"]),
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
], "codex_reasoning_items": normalized.provider_data["codex_reasoning_items"]})
messages.extend({"role": "tool", "tool_call_id": call.id, "content": "Echo result"}
               for call in normalized.tool_calls)
second = request_for(messages)
final = t.normalize_response(SimpleNamespace(status="completed", output=[
    reasoning("rs_2", "blob-two", []),
    SimpleNamespace(type="message", role="assistant", status="completed", phase=None,
                    content=[SimpleNamespace(type="output_text", text="Done.", refusal=None)])
], output_text=None, error=None))
messages.append({"role": "assistant", "content": final.content,
                 "codex_reasoning_items": final.provider_data["codex_reasoning_items"]})
messages.append({"role": "user", "content": "Again"})
third = request_for(messages)
print(json.dumps({"inputs": [first["input"], second["input"], third["input"]], "include": first["include"],
                  "instructions": [first["instructions"], second["instructions"], third["instructions"]], "tools": first_tools,
                  "answer": final.content}))
'''


def compare(upstream: Path, binary: Path, root: Path, with_soul: bool):
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):
            check_equal("Responses endpoint", self.path, "/v1/responses")
            request = json.loads(self.rfile.read(int(self.headers["content-length"])))
            requests.append(request)
            if len(requests) == 1:
                response = {"status": "completed", "output": [
                    {"type": "reasoning", "id": "rs_1", "encrypted_content": "blob-one",
                     "summary": [{"type": "summary_text", "text": "plan"}]},
                    {"type": "message", "role": "assistant", "status": "completed", "content": [
                        {"type": "output_text", "text": "Checking first."}]},
                    {"type": "function_call", "status": "completed", "id": "fc_first",
                     "call_id": "call_first", "name": "fixture_echo", "arguments": '{"text":"Echo result"}'},
                ]}
            else:
                response = {"status": "completed", "output": [
                    {"type": "reasoning", "id": "rs_2", "encrypted_content": "blob-two", "summary": []},
                    {"type": "message", "role": "assistant",
                    "status": "completed", "content": [{"type": "output_text", "text": "Done."}]}]}
                if len(requests) == 3:
                    response["output"] = response["output"][1:]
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
            state = root / "rust"
            profile_selection = []
            if with_soul:
                profile = state / "profiles" / "persona"
                profile.mkdir(parents=True)
                (profile / "config.yaml").write_text("{}\n", encoding="utf-8")
                (profile / "SOUL.md").write_text(SOUL + "\n", encoding="utf-8")
                (state / "SOUL.md").write_text("Wrong default persona must not leak.\n", encoding="utf-8")
                profile_selection = ["--profile", "persona"]
            env = {key: os.environ[key] for key in ("PATH", "SYSTEMROOT") if key in os.environ}
            env["OPENAI_API_KEY"] = "ambient-key-must-not-win"
            env["HERMES_RESPONSES_API_KEY"] = "test-only-key"
            def chat(query, *resume):
                return subprocess.run([str(binary), "--state-dir", str(state), "chat", "-q", query,
                    *resume, *profile_selection,
                    "--model", MODEL, "--base-url", base, "--api-mode", "codex_responses", "--fixture-tools", "--json"],
                    env=env, text=True, capture_output=True, check=True)
            first_turn = chat("Hi")
            session = json.loads(first_turn.stdout.splitlines()[-1])["session_id"]
            result = chat("Again", "--resume", session)
        finally:
            server.shutdown()
            thread.join()

    sys.path.insert(0, str(upstream))
    expected = json.loads(subprocess.check_output([sys.executable, "-c", REFERENCE,
        json.dumps([MODEL, TOOL, SOUL if with_soul else None])], cwd=upstream, text=True))
    check_equal("Responses input replay", [request["input"] for request in requests], expected["inputs"])
    if with_soul:
        check_equal("Responses instructions", [request["instructions"] for request in requests], expected["instructions"])
    else:
        check_equal("Responses keeps prior no-SOUL body", ["instructions" in request for request in requests], [False] * 3)
    check_equal("Responses include", [request["include"] for request in requests], [expected["include"]] * 3)
    check_equal("Responses function schemas", requests[0]["tools"], expected["tools"])
    check_equal("committed response", json.loads(result.stdout.splitlines()[-1])["response"], expected["answer"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    parser.add_argument("--soul", action="store_true", help="include the selected profile's SOUL.md")
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    binary = args.rust_binary.resolve(strict=True)
    check_equal("upstream HEAD", subprocess.check_output(["git", "-C", str(upstream), "rev-parse", "HEAD"], text=True).strip(), UPSTREAM)
    with TemporaryDirectory(prefix="hermes-responses-parity-") as directory:
        compare(upstream, binary, Path(directory).resolve(), args.soul)
    print("Buffered Responses text, preamble, reasoning replay across resume, function output replay, and schemas agree with pinned Python Hermes.")


if __name__ == "__main__":
    main()
