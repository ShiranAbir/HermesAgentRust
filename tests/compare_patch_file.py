"""Compare literal workspace patches with pinned Python Hermes."""

import argparse
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

from compare_profile_selection import run
from compare_scripted_turn import UPSTREAM, check_equal
from compare_write_file import reference_env, run_rust

REFERENCE = """
import concurrent.futures.thread
import json
from pathlib import Path
import sys
from tools.file_tools import patch_tool, read_file_tool, write_file_tool
tools = {"patch": patch_tool, "read_file": read_file_tool, "write_file": write_file_tool}
results = []
for name, arguments in json.loads(sys.argv[2]):
    arguments["path"] = str(Path(sys.argv[1]) / arguments["path"])
    results.append(json.loads(tools[name](task_id="patch-parity", **arguments)))
print(json.dumps(results))
"""


def compare(upstream, binary, root):
    workspace = root / "workspace"
    reference = root / "reference"
    original = {
        "sample.txt": b"alpha\nmarker\nmarker\nomega\n",
        "data.json": b'{"number":1}\n',
        "header.txt": b"Authorization: Bearer Synthetic123456789\nexample\n",
    }
    for directory in (workspace, reference):
        directory.mkdir()
        for name, content in original.items():
            (directory / name).write_bytes(content)
    calls = [
        ("patch", {"path": "sample.txt", "old_string": "marker", "new_string": "changed"}),
        ("patch", {"path": "sample.txt", "old_string": "marker", "new_string": "changed", "replace_all": True}),
        ("write_file", {"path": "sample.txt", "content": "blind overwrite"}),
        ("read_file", {"path": "sample.txt"}),
        ("patch", {"path": "sample.txt", "old_string": "alpha", "new_string": "first"}),
        ("write_file", {"path": "sample.txt", "content": "approved replacement"}),
        ("patch", {"path": "data.json", "old_string": "1", "new_string": "]"}),
        ("patch", {"path": "missing.txt", "old_string": "missing", "new_string": ""}),
        ("patch", {"path": "header.txt", "old_string": "example", "new_string": "updated"}),
    ]
    actual = run_rust(binary, root, workspace, [
        {"id": str(index), "name": name, "arguments": arguments}
        for index, (name, arguments) in enumerate(calls)
    ])
    expected = json.loads(run(sys.executable, "-c", REFERENCE, reference, json.dumps(calls),
                              cwd=upstream, env=reference_env(root)))
    for index, (name, _) in enumerate(calls):
        if name == "write_file":
            keys = ("stale_write_blocked", "verified", "bytes_written")
        elif name == "patch":
            keys = ("success",)
        else:
            keys = ("content",)
        for key in keys:
            check_equal(f"edit {index} field {key}", actual[index].get(key), expected[index].get(key))
    for index in (1, 4):
        check_equal(f"edit {index} diff", actual[index]["diff"].replace(str(workspace), "WORKSPACE"),
                    expected[index]["diff"].replace(str(reference), "WORKSPACE"))
    check_equal("redacts credentials in diff", "Synthetic123456789" in actual[-1]["diff"], False)
    for name in original:
        check_equal(f"file bytes of {name}", (workspace / name).read_bytes(),
                    (reference / name).read_bytes())
    check_equal("missing file remained absent", (workspace / "missing.txt").exists(), False)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    binary = args.rust_binary.resolve(strict=True)
    check_equal("upstream HEAD", run("git", "-C", upstream, "rev-parse", "HEAD"), UPSTREAM)
    with TemporaryDirectory(prefix="hermes-patch-file-parity-") as directory:
        compare(upstream, binary, Path(directory).resolve())
    print("Nine literal patch and baseline cases agree with pinned Python Hermes.")


if __name__ == "__main__":
    main()
