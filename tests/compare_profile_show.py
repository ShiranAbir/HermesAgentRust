"""Compare the Rust profile show fields shared with pinned Hermes Python."""

import argparse
from contextlib import redirect_stdout
import io
import os
from pathlib import Path
import subprocess
import sys
from types import SimpleNamespace
from unittest.mock import patch

UPSTREAM = "403e21026342e4fb5856fee10926213e10b9e678"


def pinned_python_output(upstream: Path, home: Path, profile: Path, name: str) -> str:
    os.environ["HERMES_HOME"] = str(home)
    sys.path.insert(0, str(upstream))
    import hermes_cli.profile_cmd as profile_cmd
    import hermes_cli.profiles as profiles

    output = io.StringIO()
    with (
        patch.object(profiles, "profile_exists", return_value=True),
        patch.object(profiles, "get_profile_dir", return_value=profile),
        patch.object(profiles, "_check_gateway_running", return_value=False),
        patch.object(profiles, "_served_by_running_multiplexer", return_value=False),
        patch.object(profiles, "_count_skills", return_value=0),
        patch.object(profiles, "_read_distribution_meta", return_value=(None, None, None)),
        patch.object(profiles, "find_alias_for_profile", return_value=None),
        patch.object(profiles, "read_profile_meta", return_value={}),
        redirect_stdout(output),
    ):
        profile_cmd._profile_show(SimpleNamespace(profile_name=name))
    return output.getvalue()


def rust_output(binary: Path, home: Path, name: str) -> str:
    result = subprocess.run(
        [str(binary), "--state-dir", str(home), "profile", "show", name],
        text=True,
        capture_output=True,
        check=False,
    )
    if result.returncode != 0:
        raise AssertionError(f"Rust profile show failed: {result.stderr}")
    return result.stdout


def common_fields(output: str) -> list[str]:
    fields = []
    for line in output.splitlines():
        if line.startswith("Profile:") or line.startswith("Path:"):
            fields.append(line)
        elif line.startswith("Model:"):
            fields.append(line.split(" (", 1)[0].rstrip())
        elif line.startswith(".env:") or line.startswith("SOUL.md:"):
            fields.append(line)
    return fields


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    parser.add_argument("--workspace", required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    pinned = subprocess.check_output(
        ["git", "-C", str(upstream), "rev-parse", "HEAD"], text=True
    ).strip()
    if pinned != UPSTREAM:
        raise AssertionError(f"unexpected upstream revision: {pinned}")

    workspace = args.workspace.resolve()
    workspace.mkdir(parents=True, exist_ok=True)
    home = workspace / "hermes-home"
    profile = home / "profiles" / "coder"
    profile.mkdir(parents=True)
    (profile / "config.yaml").write_text(
        "model:\n  default: safe-model\n  provider: mock-provider\n",
        encoding="utf-8",
    )
    (profile / ".env").write_text("API_KEY=ENV_SECRET_SENTINEL\n", encoding="utf-8")
    (profile / "SOUL.md").write_text("SOUL_CONTENT_SENTINEL\n", encoding="utf-8")

    python = pinned_python_output(upstream, home, profile, "coder")
    rust = rust_output(args.rust_binary.resolve(strict=True), home, "coder")
    if common_fields(python) != common_fields(rust):
        raise AssertionError(
            f"shared profile fields differ\nPython: {common_fields(python)!r}\n"
            f"Rust: {common_fields(rust)!r}"
        )
    for secret in ("ENV_SECRET_SENTINEL", "SOUL_CONTENT_SENTINEL"):
        if secret in rust:
            raise AssertionError(f"Rust profile show exposed {secret}")
    print("Pinned Python and Rust profile show agree on name, path, model, and file-presence fields; no file contents were emitted.")


if __name__ == "__main__":
    main()
