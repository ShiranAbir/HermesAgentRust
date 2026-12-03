"""Compare fixture profile selection with the pinned Python CLI."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from compare_scripted_turn import UPSTREAM, check_equal

PYTHON_SCOPE = """
import os
import hermes_cli.main
print(os.environ['HERMES_HOME'])
"""


def run(binary, *args, **kwargs):
    return subprocess.check_output(
        [str(binary), *map(str, args)], text=True, timeout=30, **kwargs,
    ).strip()


def compare(upstream, rust_binary, scratch, explicit=None, pinned=None, sticky=None):
    python_root, rust_root = scratch / "python", scratch / "rust"
    for root in (python_root, rust_root):
        root.mkdir(parents=True)
        (root / "config.yaml").write_text("{}\n", encoding="utf-8")
    for name in ("work", "lab"):
        home = python_root / "profiles" / name
        home.mkdir(parents=True)
        (home / "config.yaml").write_text("{}\n", encoding="utf-8")
        run(rust_binary, "--state-dir", rust_root, "profile", "create", name)
    if sticky:
        (python_root / "active_profile").write_text(f"{sticky}\n", encoding="utf-8")
        run(rust_binary, "--state-dir", rust_root, "profile", "use", sticky)

    def launch(root):
        return root / "profiles" / pinned if pinned else root

    flags = ["-p", explicit] if explicit else []
    env = {key: os.environ[key] for key in ("PATH", "SYSTEMROOT") if key in os.environ}
    env.update(HERMES_HOME=str(launch(python_root)), HOME=str(python_root), USERPROFILE=str(python_root))
    target = run(sys.executable, "-c", PYTHON_SCOPE, *flags, cwd=upstream, env=env)
    expected = Path(target).resolve().relative_to(python_root.resolve())
    fixture = scratch / "model.json"
    fixture.write_text(json.dumps([{
        "reply": {"type": "text", "chunks": ["selected"]},
    }]), encoding="utf-8")
    run(rust_binary, "--state-dir", launch(rust_root), *flags,
        "chat", "-q", "select profile", "--fixture", fixture, "--json")
    actual = sorted(path.parent.relative_to(rust_root) for path in rust_root.rglob("sessions.sqlite3"))
    check_equal(f"resolved profile for {(explicit, pinned, sticky)!r}", actual, [expected])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    upstream, binary = args.upstream.resolve(strict=True), args.rust_binary.resolve(strict=True)
    check_equal("upstream HEAD", run("git", "-C", upstream, "rev-parse", "HEAD"), UPSTREAM)
    with TemporaryDirectory(prefix="hermes-profile-parity-") as directory:
        for index, case in enumerate([
            {},
            {"sticky": "work"},
            {"sticky": "work", "pinned": "lab"},
            {"sticky": "work", "pinned": "lab", "explicit": "DEFAULT"},
            {"sticky": "work", "explicit": "LAB"},
        ]):
            compare(upstream, binary, Path(directory) / str(index), **case)
    print("Five CLI profile selection cases agree with pinned Python upstream.")


if __name__ == "__main__":
    main()
