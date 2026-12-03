"""Compare the selected profile's approval settings with pinned Python Hermes."""

import argparse
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

from compare_profile_selection import run
from compare_scripted_turn import UPSTREAM, check_equal

REFERENCE = """
import json
from approval import context
print(json.dumps({
    "mode": context._get_approval_mode(),
    "timeout": max(0, context._get_approval_timeout()),
    "cron_mode": context._get_cron_approval_mode(),
    "single_query_mode": context._get_single_query_approval_mode(),
    "unattended_mode": context._get_unattended_approval_mode(),
}))
"""

CASES = [
    "{}",
    "approvals: null",
    "approvals: []",
    "approvals: {mode: null, timeout: soon}",
    "approvals: {mode: ' Smart ', timeout: '450', cron_mode: approve}",
    'approvals: {mode: off, cron_mode: off, unattended_mode: "off", single_query_mode: yes}',
    'approvals: {mode: true, cron_mode: "yes", single_query_mode: " ALLOW "}',
    "approvals: {mode: manual, timeout: 1000000000000000000}",
    "approvals: {timeout: -5}",
]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    binary = args.rust_binary.resolve(strict=True)
    check_equal("upstream HEAD", run("git", "-C", upstream, "rev-parse", "HEAD"), UPSTREAM)
    with TemporaryDirectory(prefix="hermes-approval-parity-") as directory:
        root = Path(directory)
        python = root / "python"
        python.mkdir()
        rust = root / "rust"
        run(binary, "--state-dir", rust, "profile", "create", "work")
        env = {key: os.environ[key] for key in ("PATH", "SYSTEMROOT") if key in os.environ}
        env.update(HERMES_HOME=str(python), HOME=str(python), USERPROFILE=str(python))
        for case in CASES:
            (python / "config.yaml").write_text(case, encoding="utf-8")
            (rust / "profiles" / "work" / "config.yaml").write_text(case, encoding="utf-8")
            expected = json.loads(run(sys.executable, "-c", REFERENCE, cwd=upstream, env=env))
            actual = json.loads(run(binary, "--state-dir", rust, "-p", "work", "approvals", "policy"))
            check_equal(case, actual, expected)
        assert not list(rust.rglob("sessions.sqlite3")), "reading policy opened the session database"
    print(f"{len(CASES)} approval policy cases agree with pinned Python Hermes.")


if __name__ == "__main__":
    main()
