"""Compare initial Rust chat completions and session headers with pinned Python."""

import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Thread
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from compare_scripted_turn import UPSTREAM, check_equal
from compare_write_file import reference_env

KEY = "synthetic-gateway-key-32-characters"
PROFILE = "gateway-coder"
MODEL = "profile-model"
PROMPT = "Say hello"
ANSWER = "Hello from provider"
REFERENCE = r"""
import asyncio
import json
import sys
from types import MethodType
from aiohttp import web
from aiohttp.test_utils import TestClient, TestServer
from gateway.config import PlatformConfig
from gateway.platforms.api_server import APIServerAdapter

key, profile, model, prompt = json.loads(sys.argv[1])
adapter = APIServerAdapter(PlatformConfig(enabled=True, extra={"key": key}))
adapter._model_name = model

async def implicit(self, request, session_id):
    return session_id, None

def select_route(self, body, **kwargs):
    return None, {}, None

async def run_agent(self, **kwargs):
    return ({"final_response": "Hello from provider", "completed": True,
             "session_id": kwargs["session_id"]},
            {"prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0})

async def run_idempotent(self, request, body, compute, **kwargs):
    return await compute(), None

async def no_session_store(self):
    return None

adapter._implicit_chat_session = MethodType(implicit, adapter)
adapter._select_request_route = MethodType(select_route, adapter)
adapter._run_agent = MethodType(run_agent, adapter)
adapter._run_idempotent = MethodType(run_idempotent, adapter)
adapter._ensure_store_async = MethodType(no_session_store, adapter)
app = web.Application()
app.router.add_post("/v1/chat/completions", adapter._handle_chat_completions)

async def main():
    async with TestClient(TestServer(app)) as client:
        body = {"model": model, "messages": [{"role": "user", "content": prompt}]}
        unauthorized = await client.post("/v1/chat/completions", json=body)
        denied = [unauthorized.status, await unauthorized.json()]
        authorized = await client.post("/v1/chat/completions", json=body,
                                       headers={"Authorization": f"Bearer {key}"})
        result = [authorized.status, await authorized.json()]
        continued = await client.post("/v1/chat/completions",
            json={"model": model, "messages": [{"role": "user", "content": "Follow up"}]},
            headers={"Authorization": f"Bearer {key}", "X-Hermes-Session-Id": "python-session-id"})
        continued_result = [continued.status, await continued.json(),
                            continued.headers.get("X-Hermes-Session-Id")]
    print(json.dumps({"unauthorized": denied, "authorized": result,
                      "continued": continued_result}))

asyncio.run(main())
"""


class ProviderHandler(BaseHTTPRequestHandler):
    requests = []

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        body = json.loads(self.rfile.read(length))
        self.requests.append({"path": self.path, "body": body, "authorization": self.headers.get("Authorization")})
        payload = json.dumps({"choices": [{"message": {"role": "assistant", "content": ANSWER},
                                          "finish_reason": "stop"}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, *_args):
        pass


def request(base, token=None, *, session_id=None, prompt=PROMPT):
    payload = json.dumps({"model": MODEL, "messages": [{"role": "user", "content": prompt}]}).encode()
    headers = {"Content-Type": "application/json"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    if session_id:
        headers["X-Hermes-Session-Id"] = session_id
    req = Request(base + "/v1/chat/completions", data=payload, headers=headers)
    try:
        response = urlopen(req, timeout=10)
    except HTTPError as error:
        response = error
    with response:
        return response.status, json.loads(response.read()), response.headers.get("X-Hermes-Session-Id")


def normalize(result):
    status, body = result[:2]
    if status != 200:
        return status, body
    choice = body["choices"][0]
    return status, {
        "object": body["object"], "model": body["model"],
        "choice": {"index": choice["index"], "message": choice["message"],
                   "finish_reason": choice["finish_reason"]},
    }


def rust_gateway(binary, root, provider):
    state = root / "rust"
    profile = state / "profiles" / PROFILE
    profile.mkdir(parents=True)
    (profile / "config.yaml").write_text(
        f"model:\n  default: {MODEL}\n  base_url: http://127.0.0.1:{provider.server_port}/v1/\n",
        encoding="utf-8",
    )
    env = {key: os.environ[key] for key in ("PATH", "SYSTEMROOT") if key in os.environ}
    env.update(API_SERVER_HOST="127.0.0.1", API_SERVER_PORT="0", API_SERVER_KEY=KEY,
               HERMES_CHAT_COMPLETIONS_API_KEY="synthetic-provider-key")
    process = subprocess.Popen(
        [str(binary), "--state-dir", str(state), "--profile", PROFILE, "gateway"],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env,
    )
    try:
        line = process.stdout.readline()
        if not line:
            raise AssertionError(f"Rust gateway failed to bind: {process.stderr.read()}")
        base = line.strip().removeprefix("Gateway API listening at ")
        denied = request(base)
        result = request(base, KEY)
        continued = request(base, KEY, session_id=result[2], prompt="Follow up")
        process.send_signal(signal.SIGINT)
        if process.wait(timeout=5) != 0:
            raise AssertionError("Rust gateway did not shut down cleanly")
        return {"unauthorized": denied, "authorized": result, "continued": continued}
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()


def compare(upstream, binary, root):
    provider = ThreadingHTTPServer(("127.0.0.1", 0), ProviderHandler)
    thread = Thread(target=provider.serve_forever, daemon=True)
    thread.start()
    try:
        env = reference_env(root)
        expected = json.loads(subprocess.check_output(
            [sys.executable, "-c", REFERENCE, json.dumps([KEY, PROFILE, MODEL, PROMPT])],
            cwd=upstream, env=env, text=True, timeout=30,
        ))
        expected = {name: (result[0], result[1]) if name != "continued" else
                    (result[0], result[1], result[2]) for name, result in expected.items()}
        actual = rust_gateway(binary, root, provider)
        check_equal("unauthorized chat completion", actual["unauthorized"][:2], expected["unauthorized"])
        check_equal("compatible chat completion response", normalize(actual["authorized"][:2]),
                    normalize(expected["authorized"]))
        check_equal("session header is returned and echoed on continuation",
                    (actual["authorized"][2] == actual["continued"][2],
                     expected["continued"][2] == "python-session-id"), (True, True))
        check_equal("continued chat completion response", normalize(actual["continued"][:2]),
                    normalize(expected["continued"]))
        calls = ProviderHandler.requests
        check_equal("provider receives two configured-model requests", len(calls), 2)
        check_equal("configured provider path", calls[0]["path"], "/v1/chat/completions")
        check_equal("configured provider auth", calls[0]["authorization"], "Bearer synthetic-provider-key")
        check_equal("first request body uses profile model and plain user text", calls[0]["body"], {
            "model": MODEL, "messages": [{"role": "user", "content": PROMPT}], "stream": False,
        })
        check_equal("continued request replays durable history", calls[1]["body"]["messages"], [
            {"role": "user", "content": PROMPT},
            {"role": "assistant", "content": ANSWER},
            {"role": "user", "content": "Follow up"},
        ])
    finally:
        provider.shutdown()
        provider.server_close()
        thread.join(timeout=2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    binary = args.rust_binary.resolve(strict=True)
    check_equal("upstream HEAD", subprocess.check_output(
        ["git", "-C", str(upstream), "rev-parse", "HEAD"], text=True,
    ).strip(), UPSTREAM)
    with TemporaryDirectory(prefix="hermes-gateway-chat-") as directory:
        compare(upstream, binary, Path(directory))
    print("Authenticated chat-completions response and session-header behavior agree with pinned Python.")


if __name__ == "__main__":
    main()
