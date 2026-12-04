"""Compare the initial native gateway HTTP routes with pinned Python Hermes."""

import argparse
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from compare_profile_selection import run
from compare_scripted_turn import UPSTREAM, check_equal
from compare_write_file import reference_env

KEY = "synthetic-gateway-key-32-characters"
PROFILE = "gateway-coder"
REFERENCE = r"""
import asyncio
import json
import sys
from unittest.mock import patch
from aiohttp import web
from aiohttp.test_utils import TestClient, TestServer
from gateway.config import PlatformConfig
from gateway.platforms.api_server import APIServerAdapter

key, profile = json.loads(sys.argv[1])
with patch("hermes_cli.profiles.get_active_profile_name", return_value=profile):
    adapter = APIServerAdapter(PlatformConfig(enabled=True, extra={"key": key}))
weak = APIServerAdapter(PlatformConfig(enabled=True, extra={"key": "your_api_server_secret_here"}))
app = web.Application()
app.router.add_get("/health", adapter._handle_health)
app.router.add_get("/v1/health", adapter._handle_health)
app.router.add_get("/v1/models", adapter._handle_models)

async def main():
    async with TestClient(TestServer(app)) as client:
        health = []
        for path in ("/health", "/v1/health"):
            response = await client.get(path)
            health.append([response.status, await response.json()])
        unauthorized = await client.get("/v1/models")
        unauthorized_result = [unauthorized.status, await unauthorized.json()]
        wrong = await client.get("/v1/models", headers={"Authorization": "Bearer wrong-key"})
        wrong_result = [wrong.status, await wrong.json()]
        authorized = await client.get("/v1/models", headers={"Authorization": f"Bearer {key}"})
        body = await authorized.json()
        for model in body["data"]:
            model.pop("created", None)
        authorized_result = [authorized.status, body]
    print(json.dumps({
        "health": health,
        "models_unauthorized": unauthorized_result,
        "models_wrong_key": wrong_result,
        "models_authorized": authorized_result,
        "key_startup_guard": adapter._api_key_passes_startup_guard(),
        "weak_key_startup_guard": weak._api_key_passes_startup_guard(),
    }))

asyncio.run(main())
"""


def request(base, path, token=None):
    headers = {"Authorization": f"Bearer {token}"} if token else {}
    request = Request(base + path, headers=headers)
    try:
        response = urlopen(request, timeout=5)
    except HTTPError as error:
        response = error
    with response:
        body = json.loads(response.read())
        if path == "/v1/models" and response.status == 200:
            for model in body["data"]:
                model.pop("created", None)
        return response.status, body


def run_gateway(binary, state):
    env = {key: os.environ[key] for key in ("PATH", "SYSTEMROOT") if key in os.environ}
    env.update(API_SERVER_HOST="127.0.0.1", API_SERVER_PORT="0", API_SERVER_KEY=KEY)
    process = subprocess.Popen(
        [str(binary), "--state-dir", str(state), "--profile", PROFILE, "gateway"],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env,
    )
    try:
        line = process.stdout.readline()
        if not line:
            error = process.stderr.read()
            raise AssertionError(f"gateway failed before binding: {error}")
        prefix = "Gateway API listening at "
        check_equal("gateway ready line", line.startswith(prefix), True)
        base = line[len(prefix):].strip()
        health = [list(request(base, path)) for path in ("/health", "/v1/health")]
        no_key = list(request(base, "/v1/models"))
        wrong_key = list(request(base, "/v1/models", "wrong-key"))
        good_key = list(request(base, "/v1/models", KEY))
        process.send_signal(signal.SIGINT)
        status = process.wait(timeout=5)
        check_equal("gateway clean shutdown status", status, 0)
        weak_env = dict(env, API_SERVER_KEY="your_api_server_secret_here")
        weak_start = subprocess.run(
            [str(binary), "--state-dir", str(state), "--profile", PROFILE, "gateway"],
            capture_output=True, text=True, env=weak_env, timeout=10,
        )
        placeholder_accepted = weak_start.returncode == 0
        check_equal("long placeholder key startup rejection", placeholder_accepted, False)
        check_equal(
            "placeholder startup error names its setting",
            "API_SERVER_KEY is required" in weak_start.stderr,
            True,
        )
        return {
            "health": health,
            "models_unauthorized": no_key,
            "models_wrong_key": wrong_key,
            "models_authorized": good_key,
            "key_startup_guard": status == 0,
            "weak_key_startup_guard": placeholder_accepted,
        }
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()


def compare(upstream, binary, root):
    state = root / "rust"
    profile = state / "profiles" / PROFILE
    profile.mkdir(parents=True)
    (profile / "config.yaml").write_text("{}\n", encoding="utf-8")
    expected = json.loads(run(
        sys.executable, "-c", REFERENCE, json.dumps([KEY, PROFILE]),
        cwd=upstream, env=reference_env(root),
    ))
    actual = run_gateway(binary, state)
    check_equal("gateway health, auth, model listing, and startup guard", actual, expected)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    binary = args.rust_binary.resolve(strict=True)
    check_equal("upstream HEAD", run("git", "-C", upstream, "rev-parse", "HEAD"), UPSTREAM)
    with TemporaryDirectory(prefix="hermes-gateway-http-") as directory:
        compare(upstream, binary, Path(directory))
    print("Gateway health, authenticated models, key guard, profile naming, and shutdown agree with pinned Python Hermes.")


if __name__ == "__main__":
    main()
