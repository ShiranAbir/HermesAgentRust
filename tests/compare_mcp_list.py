"""Compare safe MCP server summaries with the pinned Python profile semantics."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from compare_scripted_turn import UPSTREAM, check_equal

REFERENCE = r'''
import json
from hermes_cli.config import load_config
from hermes_cli.mcp_config import _get_mcp_servers, _tool_filters
from tools.mcp.common import mcp_server_enabled
servers = []
for name, cfg in sorted(_get_mcp_servers(load_config()).items()):
    if not isinstance(cfg, dict):
        continue
    transport = "http" if "url" in cfg else "stdio" if "command" in cfg else "unknown"
    include, exclude = _tool_filters(cfg)
    tools = f"{len(include)} selected" if include is not None else f"-{len(exclude)} excluded" if exclude else "all"
    servers.append({"name": name, "transport": transport, "tools": tools, "enabled": mcp_server_enabled(cfg)})
print(json.dumps(servers, sort_keys=True))
'''

CONFIG = '''
mcp_servers:
  alpha:
    url: https://secret.example/path?token=SECRET
    headers: {Authorization: bearer-secret}
    env: {TOKEN: env-secret}
    tools: {include: []}
  beta:
    command: private-secret-command
    args: [private-secret-arg]
    disabled: yes
    tools: {exclude: [one, two]}
  gamma: {command: x, enabled: false, disabled: false}
'''


def run(*args, **kwargs):
    return subprocess.check_output([str(arg) for arg in args], text=True, timeout=30, **kwargs).strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    binary = args.rust_binary.resolve(strict=True)
    check_equal("upstream HEAD", run("git", "-C", upstream, "rev-parse", "HEAD"), UPSTREAM)
    with TemporaryDirectory(prefix="hermes-mcp-list-") as directory:
        temp = Path(directory)
        python_home, rust_home = temp / "python", temp / "rust"
        python_profile = python_home / "profiles" / "work"
        python_profile.mkdir(parents=True)
        rust_home.mkdir()
        run(binary, "--state-dir", rust_home, "profile", "create", "work")
        (python_profile / "config.yaml").write_text(CONFIG, encoding="utf-8")
        (rust_home / "profiles" / "work" / "config.yaml").write_text(CONFIG, encoding="utf-8")
        env = {key: os.environ[key] for key in ("PATH", "SYSTEMROOT") if key in os.environ}
        env.update(HERMES_HOME=str(python_profile), HOME=str(python_home), USERPROFILE=str(python_home))
        expected = json.loads(run(sys.executable, "-c", REFERENCE, cwd=upstream, env=env))
        actual = json.loads(run(binary, "--state-dir", rust_home, "-p", "work", "mcp", "list", "--json"))
        if actual != expected:
            raise AssertionError(f"MCP summaries differ:\nPython: {expected!r}\nRust: {actual!r}")
        raw = json.dumps(actual)
        for secret in ("secret.example", "SECRET", "bearer-secret", "env-secret", "private-secret"):
            if secret in raw:
                raise AssertionError(f"unsafe configured value appeared in output: {secret!r}")
    print("PASS: MCP summaries match Python safe-field projection")


if __name__ == "__main__":
    main()
