"""Compare native new-file creation with pinned Python Hermes."""

import argparse
import json
import os
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

from compare_profile_selection import run
from compare_scripted_turn import UPSTREAM, check_equal

REFERENCE = """
import concurrent.futures.thread
import json
import sys
from tools.file_tools import write_file_tool
print(json.dumps(json.loads(write_file_tool(sys.argv[1], sys.argv[2], task_id='create-parity'))))
"""


def compare(upstream, binary, root, relative, content="hello, δ\n", valid=True, same_error=False):
    root.mkdir()
    workspace = root / "workspace"
    workspace.mkdir()
    state = root / "state"
    state.mkdir()
    (state / "config.yaml").write_text("approvals: {single_query_mode: approve}\n", encoding="utf-8")
    fixture = root / "replies.json"
    fixture.write_text(json.dumps([
        {"reply": {"type": "tool_calls", "calls": [
            {"id": "create", "name": "write_file", "arguments": {"path": relative, "content": content}}
        ]}},
        {"reply": {"type": "text", "chunks": ["Done."]}},
    ]), encoding="utf-8")
    events = run(binary, "--state-dir", state, "chat", "-q", "create",
                 "--fixture", fixture, "--toolset", "file", "--workspace", workspace, "--json")
    session = json.loads(events.splitlines()[-1])["session_id"]
    transcript = json.loads(run(binary, "--state-dir", state, "transcript", session))
    actual = json.loads(next(message["content"] for message in transcript if message["role"] == "tool"))
    reference = root / "reference"
    reference.mkdir()
    python = root / "python"
    python.mkdir()
    env = {key: os.environ[key] for key in ("PATH", "SYSTEMROOT") if key in os.environ}
    env.update(HERMES_HOME=str(python), HOME=str(python), USERPROFILE=str(python))
    expected = json.loads(run(sys.executable, "-c", REFERENCE, reference / relative, content, cwd=upstream, env=env))
    if not valid:
        check_equal("Rust refusal", "error" in actual, True)
        check_equal("Python refusal", "error" in expected, True)
        if same_error:
            check_equal("refusal message", actual["error"], expected["error"])
        check_equal("Rust destination absent", (workspace / relative).exists(), False)
        check_equal("Python destination absent", (reference / relative).exists(), False)
        check_equal("Rust parent absent", (workspace / relative).parent.exists(), False)
        return

    def comparable(result, base):
        return {
            "bytes_written": result["bytes_written"],
            "verified": result["verified"],
            "dirs_created": result["dirs_created"],
            "resolved_path": Path(result["resolved_path"]).relative_to(base),
            "files_modified": [Path(path).relative_to(base) for path in result["files_modified"]],
        }
    check_equal("write result", comparable(actual, workspace), comparable(expected, reference))
    check_equal("file bytes", (workspace / relative).read_bytes(), (reference / relative).read_bytes())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    binary = args.rust_binary.resolve(strict=True)
    check_equal("upstream HEAD", run("git", "-C", upstream, "rev-parse", "HEAD"), UPSTREAM)
    with TemporaryDirectory(prefix="hermes-write-file-parity-") as directory:
        root = Path(directory).resolve()
        compare(upstream, binary, root / "existing", "created.txt")
        compare(upstream, binary, root / "missing", "docs/notes/created.txt")
        for extension, good, bad in [
            ("json", '{"ready": true}', '{"ready": NaN}'),
            ("yaml", "---\nvalue: !Sub 'sample'\n---\nvalue: !Ref Key\n", "value: [broken\n"),
            ("toml", "[section]\nvalue = 1\n", "[section\nvalue = 1\n"),
        ]:
            relative = f"structured/example.{extension}"
            compare(upstream, binary, root / f"{extension}-valid", relative, good)
            compare(upstream, binary, root / f"{extension}-invalid", relative, bad, valid=False)
        status = (
            "File unchanged since last read. The content from "
            "the earlier read_file result in this conversation is "
            "still current — refer to that instead of re-reading."
        )
        for case, content in [
            ("numbered", "  5|first\n6|second\n7|third\n\nplain\nother"),
            ("status", f"Read result: {status}"),
        ]:
            compare(upstream, binary, root / case, "docs/created.txt", content,
                    valid=False, same_error=True)
        for case, content in [
            ("single", "1|one\n"),
            ("nonconsecutive", "5|first\n7|third\n"),
            ("mixed", "plain\n1|one\nmore\n2|two\nother\n"),
        ]:
            compare(upstream, binary, root / case, "docs/created.txt", content)
    print("Thirteen workspace creation, syntax, and display guard cases agree with pinned Python Hermes.")


if __name__ == "__main__":
    main()
