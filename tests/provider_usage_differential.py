#!/usr/bin/env python3
"""Differential-check Rust buffered usage events against pinned Hermes normalization."""

from __future__ import annotations

import argparse
import json
import os
import socket
import subprocess
import sys
import tempfile
import threading
import types
from pathlib import Path

PINNED_HEAD = "403e21026342e4fb5856fee10926213e10b9e678"


def load_pinned_normalizer(upstream: Path):
    head = subprocess.check_output(
        ["git", "-C", str(upstream), "rev-parse", "HEAD"], text=True
    ).strip()
    if head != PINNED_HEAD:
        raise RuntimeError(f"expected upstream {PINNED_HEAD}, got {head}")

    # usage_pricing imports unrelated model metadata/network helpers. Stub those
    # imports so this differential exercises the pinned normalization code only.
    package = types.ModuleType("agent")
    package.__path__ = [str(upstream / "agent")]
    sys.modules["agent"] = package
    metadata = types.ModuleType("agent.model_metadata")
    metadata.fetch_endpoint_model_metadata = lambda *args, **kwargs: None
    metadata.fetch_model_metadata = lambda *args, **kwargs: None
    metadata.strip_codex_context_variant_suffix = lambda model: model
    sys.modules["agent.model_metadata"] = metadata
    utils = types.ModuleType("utils")
    utils.base_url_host_matches = lambda *args, **kwargs: False
    utils.base_url_hostname = lambda *args, **kwargs: ""
    utils.base_url_origin = lambda *args, **kwargs: ("", "", None)
    sys.modules["utils"] = utils
    from agent.usage_pricing import normalize_usage

    return normalize_usage


def serve_once(listener: socket.socket, provider: str, usage: dict, streaming: bool) -> None:
    conn, _ = listener.accept()
    with conn:
        conn.settimeout(5)
        data = bytearray()
        while b"\r\n\r\n" not in data:
            chunk = conn.recv(4096)
            if not chunk:
                raise RuntimeError("client closed before request headers")
            data.extend(chunk)
        headers, body = bytes(data).split(b"\r\n\r\n", 1)
        length = 0
        for line in headers.split(b"\r\n")[1:]:
            if line.lower().startswith(b"content-length:"):
                length = int(line.split(b":", 1)[1])
        while len(body) < length:
            body += conn.recv(4096)
        if streaming:
            if provider == "chat_completions":
                frames = [
                    {"choices": [{"index": 0, "delta": {"content": "Hello"}, "finish_reason": None}]},
                    {"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]},
                    {"choices": [], "usage": usage},
                    "[DONE]",
                ]
            elif provider == "anthropic_messages":
                start_usage = {key: value for key, value in usage.items() if key != "output_tokens"}
                delta_usage = {"output_tokens": usage.get("output_tokens", 0)}
                frames = [
                    {"type": "message_start", "message": {"role": "assistant", "usage": start_usage}},
                    {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": "Hello"}},
                    {"type": "content_block_stop", "index": 0},
                    {"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": delta_usage},
                    {"type": "message_stop"},
                ]
            else:
                frames = [
                    {"type": "response.output_text.delta", "delta": "Hello"},
                    {"type": "response.completed", "response": {
                        "status": "completed",
                        "output": [{"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Hello"}]}],
                        "usage": usage,
                    }},
                ]
            conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n")
            for frame in frames:
                payload = "[DONE]" if frame == "[DONE]" else json.dumps(frame)
                conn.sendall(f"data: {payload}\n\n".encode())
            return
        if provider == "chat_completions":
            response = {
                "choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": "Hello"}}],
                "usage": usage,
            }
        elif provider == "anthropic_messages":
            response = {
                "role": "assistant", "stop_reason": "end_turn",
                "content": [{"type": "text", "text": "Hello"}], "usage": usage,
            }
        else:
            response = {
                "status": "completed",
                "output": [{"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Hello"}]}],
                "usage": usage,
            }
        payload = json.dumps(response).encode()
        conn.sendall(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n"
            + f"Content-Length: {len(payload)}\r\n\r\n".encode()
            + payload
        )


def check_case(binary: Path, normalize_usage, provider: str, usage: dict, api_mode: str | None = None, streaming: bool = False):
    mode = api_mode or provider
    expected = normalize_usage(usage, api_mode=mode)
    listener = socket.socket()
    listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    listener.bind(("127.0.0.1", 0))
    listener.listen(1)
    base_url = f"http://127.0.0.1:{listener.getsockname()[1]}/v1"
    server = threading.Thread(target=serve_once, args=(listener, provider, usage, streaming), daemon=True)
    server.start()
    with tempfile.TemporaryDirectory(prefix="hermes-usage-diff-") as state_dir:
        credential = {
            "chat_completions": ("HERMES_CHAT_COMPLETIONS_API_KEY", "diff-chat-key"),
            "anthropic_messages": ("HERMES_ANTHROPIC_MESSAGES_API_KEY", "diff-anthropic-key"),
            "codex_responses": ("HERMES_RESPONSES_API_KEY", "diff-responses-key"),
        }[provider]
        env = os.environ.copy()
        env[credential[0]] = credential[1]
        command = [
            str(binary), "--state-dir", state_dir, "chat", "-q", "Hi", "--model", "test",
            "--base-url", base_url, "--api-mode", provider, "--json",
        ]
        if streaming:
            command.append("--stream")
        result = subprocess.run(command, env=env, text=True, capture_output=True, timeout=20)
    listener.close()
    server.join(timeout=5)
    if server.is_alive():
        raise RuntimeError(f"{provider}: loopback server did not finish")
    if result.returncode:
        raise RuntimeError(f"{provider}: Rust CLI failed: {result.stderr}")
    events = [json.loads(line) for line in result.stdout.splitlines()]
    usage_events = [event for event in events if event.get("type") == "usage"]
    if len(usage_events) != 1:
        raise AssertionError(f"{provider}: expected one usage event, got {usage_events!r}")
    actual = usage_events[0]
    want = {
        "input_tokens": expected.input_tokens,
        "output_tokens": expected.output_tokens,
        "cache_read_tokens": expected.cache_read_tokens,
        "cache_write_tokens": expected.cache_write_tokens,
    }
    got = {key: actual[key] for key in want}
    if got != want:
        raise AssertionError(f"{provider} {usage!r}: Rust {got!r} != pinned Python {want!r}")
    print(f"{provider} ({'stream' if streaming else 'buffered'}): {usage!r} -> {got!r}")


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("rust_binary", type=Path)
    parser.add_argument("--upstream", type=Path, default=Path("/workspace/hermes-upstream"))
    args = parser.parse_args()
    normalize_usage = load_pinned_normalizer(args.upstream)
    check_case(
        args.rust_binary, normalize_usage, "chat_completions",
        {"input_tokens": "100", "output_tokens": 5.9, "cache_read_input_tokens": "20", "cache_write_tokens": 3.2},
    )
    check_case(
        args.rust_binary, normalize_usage, "anthropic_messages",
        {"input_tokens": "80", "output_tokens": 5.9, "cache_read_input_tokens": "20", "cache_creation_input_tokens": 4},
    )
    check_case(
        args.rust_binary, normalize_usage, "codex_responses",
        {"input_tokens": "100", "output_tokens": 5.9, "input_tokens_details": {"cached_tokens": "20", "cache_write_tokens": 3.2}},
    )
    check_case(
        args.rust_binary, normalize_usage, "chat_completions",
        {"prompt_tokens": -3, "completion_tokens": "not-a-number", "prompt_tokens_details": {"cached_tokens": -1}},
    )
    check_case(
        args.rust_binary, normalize_usage, "chat_completions",
        {"prompt_tokens": "100", "completion_tokens": 5.9, "prompt_tokens_details": {"cached_tokens": "20", "cache_write_tokens": 3}},
        streaming=True,
    )
    check_case(
        args.rust_binary, normalize_usage, "anthropic_messages",
        {"input_tokens": "80", "output_tokens": 5.9, "cache_read_input_tokens": "20", "cache_creation_input_tokens": 4},
        streaming=True,
    )
    check_case(
        args.rust_binary, normalize_usage, "codex_responses",
        {"input_tokens": "100", "output_tokens": 5.9, "input_tokens_details": {"cached_tokens": "20", "cache_write_tokens": 3}},
        streaming=True,
    )


if __name__ == "__main__":
    main()
