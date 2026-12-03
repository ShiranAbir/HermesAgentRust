"""Compare workspace reads and filename searches against pinned Python Hermes."""

import argparse
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

from compare_profile_selection import run
from compare_scripted_turn import UPSTREAM, check_equal

PYTHON_READ = """
import json
import sys
from tools.file_tools import read_file_tool, search_tool
calls = json.loads(sys.argv[1])
print(json.dumps([
    json.loads((search_tool if 'target' in call else read_file_tool)(
        **call, task_id=f'file-parity-{index}'))
    for index, call in enumerate(calls)
]))
"""


def compare(upstream, binary, root):
    project = root / "project"
    project.mkdir()
    (project / "notes.txt").write_bytes("\ufeffalpha\r\n\r\nδ\nlast".encode())
    (project / "empty.txt").touch()
    (project / "wide.txt").write_bytes(("x" * 2000 + "\n").encode() * 70)
    (project / "long.txt").write_bytes(("x" * 2600 + "\nsecond\n").encode())
    listing = project / "listing"
    listing.mkdir()
    (listing / "subdirectory").mkdir()
    (listing / "file.txt").write_text("text", encoding="utf-8")
    if os.name == "posix":
        (listing / "two\nrows").touch()
        (listing / "link").symlink_to("file.txt")
    capped = project / "capped"
    capped.mkdir()
    for index in range(503):
        (capped / f"f{index:03}").touch()
    search = project / "search"
    (search / "subtree").mkdir(parents=True)
    (search / "other.txt").touch()
    (search / "top.rs").touch()
    (search / "subtree" / "nested.rs").touch()
    cases = [
        {"path": "notes.txt", "offset": 1, "limit": 2},
        {"path": "notes.txt", "offset": 2, "limit": 9},
        {"path": "notes.txt", "offset": -2, "limit": 1},
        {"path": "notes.txt", "offset": -100, "limit": 9},
        {"path": "notes.txt", "offset": 99},
        {"path": "empty.txt"},
        {"path": "long.txt"},
        {"path": "wide.txt"},
        {"path": "listing"},
        {"path": "capped"},
        {"path": "."},
        {"path": "search", "target": "files", "pattern": "*.rs"},
        {"path": "search", "target": "files", "pattern": "subtree"},
        {"path": "search", "target": "files", "pattern": "*.missing"},
        {"path": "search/top.rs", "target": "files", "pattern": "*.rs"},
        {"path": "search/top.rs", "target": "files", "pattern": "*.missing"},
        {"path": "search/top.rs", "target": "files", "pattern": "*.rs", "offset": 1},
    ]
    calls = [
        {"id": str(index), "name": "search_files" if "target" in case else "read_file", "arguments": case}
        for index, case in enumerate(cases)
    ]
    fixture = root / "replies.json"
    fixture.write_text(json.dumps([
        {"reply": {"type": "tool_calls", "calls": calls}},
        {"reply": {"type": "text", "chunks": ["Done."]}},
    ]), encoding="utf-8")
    state = root / "state"
    events = run(binary, "--state-dir", state, "chat", "-q", "read files",
                 "--fixture", fixture, "--toolset", "file", "--workspace", project, "--json")
    committed = json.loads(events.splitlines()[-1])
    transcript = json.loads(run(binary, "--state-dir", state, "transcript", committed["session_id"]))
    actual = [json.loads(message["content"]) for message in transcript if message["role"] == "tool"]

    python_home = root / "python"
    python_home.mkdir()
    env = {key: os.environ[key] for key in ("PATH", "SYSTEMROOT") if key in os.environ}
    env.update(HERMES_HOME=str(python_home), HOME=str(python_home), USERPROFILE=str(python_home))
    reference = [dict(case, path=str(project / case["path"])) for case in cases]
    expected = json.loads(run(sys.executable, "-c", PYTHON_READ, json.dumps(reference), cwd=upstream, env=env))
    check_equal("result count", len(actual), len(expected))
    for case, result, baseline in zip(cases, actual, expected):
        if "files" in baseline:
            baseline["files"] = sorted(str(Path(path).relative_to(project)) for path in baseline["files"])
            result["files"] = sorted(result["files"])
        check_equal(case, result, baseline)
    return len(cases)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    binary = args.rust_binary.resolve(strict=True)
    check_equal("upstream HEAD", run("git", "-C", upstream, "rev-parse", "HEAD"), UPSTREAM)
    with TemporaryDirectory(prefix="hermes-read-file-parity-") as directory:
        count = compare(upstream, binary, Path(directory).resolve())
    print(f"{count} workspace read and filename search cases agree with pinned Python Hermes.")


if __name__ == "__main__":
    main()
