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
    heavy_indent = b" " * (4 * 1024 * 1024)
    original = {
        "sample.txt": b"alpha\nmarker\nmarker\nomega\n",
        "data.json": b'{"number":1}\n',
        "header.txt": b"Authorization: Bearer Synthetic123456789\nexample\n",
        "trimmed.txt": b"  fn greet() {\n    return 1;   \n}\n",
        "ambiguous.txt": b"  repeated\n\n    repeated\n",
        "whitespace.txt": b"x\n",
        "heavy.txt": heavy_indent + b"x\n" + heavy_indent + b"x",
        "spacing.txt": b"let\tvalue  =\t1;\n",
        "indent-space.txt": b"    a  b\n",
        "escape.txt": b"call(\t1)\n",
        "indent-flex.txt": b"  run()\n",
        "newline-drift.txt": b"first\nsecond\n",
        "tab-escape.txt": b"call(\t1)",
        "cr-escape.txt": b"value:\r1",
        "already-applied.txt": b"prefix target value is here suffix\n",
        "already-ambiguous.txt": b"  foo\n\tfoo\nalready applied target text\n",
        "hardwrap.txt": b"prefix\r\n  soft-\r\n  wrap\tline  \r\nsuffix\r\n",
        "hardwrap-competitor.txt": "hard\nwrap | hard\n\u00a0wrap".encode(),
        "uni-quote.txt": "say \u201chi\u201d \u2014 now\n".encode(),
        "uni-all.txt": "a\u2019b 1\na\u2018b 2\n".encode(),
        "uni-ambiguous.txt": "a\u2019b 1\na\u2018b 2\n".encode(),
        "uni-dash.txt": "x \u2014 y = 1\n".encode(),
        "uni-lines.txt": "  \u201ca\u201d\n  \u201cb\u201d\n".encode(),
        "uni-space.txt": "a\u00a0b = 1\n".encode(),
        "uni-inside.txt": "x\u2014y\n".encode(),
        "uni-long.txt": "q \u201cv\u201d tail\n".encode(),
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
        ("patch", {
            "path": "trimmed.txt",
            "old_string": "fn greet() {\n  return 1;\n}",
            "new_string": "fn greet() {\n  return 2;\n}",
        }),
        ("patch", {
            "path": "whitespace.txt",
            "old_string": " " * 32 + "x",
            "new_string": "y",
        }),
        ("patch", {
            "path": "heavy.txt",
            "old_string": "x ",
            "new_string": "x\nx",
            "replace_all": True,
        }),
        ("patch", {
            "path": "ambiguous.txt",
            "old_string": "repeated",
            "new_string": "changed",
        }),
        ("patch", {
            "path": "spacing.txt",
            "old_string": "let value = 1;",
            "new_string": "let value = 2;",
        }),
        ("patch", {
            "path": "indent-space.txt",
            "old_string": " a b",
            "new_string": " a c",
        }),
        ("patch", {
            "path": "escape.txt",
            "old_string": "call(\\t1)",
            "new_string": "call(\\t2)",
        }),
        ("patch", {
            "path": "indent-flex.txt",
            "old_string": "run()",
            "new_string": "done()",
        }),
        ("patch", {
            "path": "newline-drift.txt",
            "old_string": "first\\nsecond",
            "new_string": "first\\nthird",
        }),
        ("patch", {
            "path": "tab-escape.txt",
            "old_string": "call(\\t1)",
            "new_string": "call(\\t2)",
        }),
        ("patch", {
            "path": "cr-escape.txt",
            "old_string": "value:\\r1",
            "new_string": "value:\\r2",
        }),
        ("patch", {
            "path": "already-applied.txt",
            "old_string": "missing target anchor",
            "new_string": "target value is here",
        }),
        ("write_file", {"path": "already-applied.txt", "content": "must stay blocked"}),
        ("patch", {
            "path": "already-ambiguous.txt",
            "old_string": "foo ",
            "new_string": "already applied target text",
        }),
        ("write_file", {"path": "already-ambiguous.txt", "content": "must stay blocked"}),
        ("patch", {
            "path": "hardwrap.txt",
            "old_string": "soft- wrap line",
            "new_string": "folded",
        }),
        ("patch", {
            "path": "hardwrap-competitor.txt",
            "old_string": "hard wrap",
            "new_string": "joined content",
        }),
        ("patch", {"path": "uni-quote.txt", "old_string": 'say "hi" -- now', "new_string": 'say "bye" -- now'}),
        ("patch", {"path": "uni-all.txt", "old_string": "a'b", "new_string": "a'cc", "replace_all": True}),
        ("patch", {"path": "uni-ambiguous.txt", "old_string": "a'b", "new_string": "a'cc"}),
        ("patch", {"path": "uni-dash.txt", "old_string": "x -- y = 1", "new_string": "x -- y = 2"}),
        ("patch", {"path": "uni-lines.txt", "old_string": '"a"\n"b"', "new_string": '"a"\n"c"'}),
        ("patch", {"path": "uni-space.txt", "old_string": "a b = 1", "new_string": "a b = 2"}),
        ("patch", {"path": "uni-inside.txt", "old_string": "-y", "new_string": "z"}),
        ("patch", {"path": "uni-long.txt", "old_string": 'q "v" tail', "new_string": 'q "v" tail ' + "ab" * 120}),
    ]
    actual = run_rust(binary, root, workspace, [
        {"id": str(index), "name": name, "arguments": arguments}
        for index, (name, arguments) in enumerate(calls)
    ])
    expected = json.loads(run(sys.executable, "-c", REFERENCE, reference, json.dumps(calls),
                              cwd=upstream, env=reference_env(root)))
    for index, (name, _) in enumerate(calls):
        # The Rust workspace tool caps persisted files at 16 MiB. The pinned
        # Python writer accepts this deliberately over-limit replacement, so
        # assert the safer bounded refusal explicitly instead of requiring parity.
        if index == 11:
            check_equal("over-limit replace_all was refused", actual[index].get("success"), False)
            check_equal("over-limit refusal retained its reason",
                        "workspace file size limit" in actual[index].get("error", ""), True)
            continue
        if name == "write_file":
            keys = ("stale_write_blocked", "verified", "bytes_written")
        elif name == "patch":
            keys = ("success",)
        else:
            keys = ("content",)
        for key in keys:
            check_equal(f"edit {index} field {key}", actual[index].get(key), expected[index].get(key))
    check_equal("newline escape drift was refused", actual[17].get("success"), False)
    check_equal("newline escape drift reason", actual[17].get("error"), expected[17].get("error"))
    check_equal("newline escape drift retained source bytes",
                (workspace / "newline-drift.txt").read_bytes(), original["newline-drift.txt"])
    check_equal("already-applied no-op succeeds", actual[20].get("success"), True)
    check_equal("already-applied no-op is marked", actual[20].get("no_change"), True)
    check_equal("already-applied no-op reports no modified files",
                actual[20].get("files_modified"), None)
    check_equal("no-op did not grant overwrite authority", actual[21].get("stale_write_blocked"), True)
    check_equal("ambiguous edit with applied target is a no-op", actual[22].get("no_change"), True)
    check_equal("ambiguous applied target reports success", actual[22].get("success"), True)
    check_equal("ambiguous no-op did not grant overwrite authority", actual[23].get("stale_write_blocked"), True)
    check_equal("pinned Python finds a Unicode-whitespace competitor",
                "Found 2 matches" in expected[25].get("error", ""), True)
    check_equal("native fallback declines the ambiguous competitor", actual[25].get("success"), False)
    check_equal("ambiguous competitor retained source bytes",
                (workspace / "hardwrap-competitor.txt").read_bytes(),
                original["hardwrap-competitor.txt"])
    check_equal("pinned Python refuses ambiguous unicode matches",
                "Found 2 matches" in expected[28].get("error", ""), True)
    check_equal("native refuses ambiguous unicode matches", actual[28].get("success"), False)
    check_equal("mid-expansion start is not matched", actual[32].get("success"), False)
    for index in (1, 4, 9, 10, 13, 14, 15, 16, 24, 26, 27, 29, 30, 31, 33):
        check_equal(f"edit {index} diff", actual[index]["diff"].replace(str(workspace), "WORKSPACE"),
                    expected[index]["diff"].replace(str(reference), "WORKSPACE"))
    check_equal("redacts credentials in diff", "Synthetic123456789" in actual[8]["diff"], False)
    for name in original:
        if name == "heavy.txt":
            check_equal("over-limit Rust source remained unchanged",
                        (workspace / name).read_bytes(), original[name])
            check_equal("Python accepted a result above the Rust file limit",
                        (reference / name).stat().st_size > 16 * 1024 * 1024, True)
            continue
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
    print("Thirty-four patch, no-op, hard-wrap, unicode-normalized, and write-baseline cases match pinned Python; unsupported whitespace competitors are refused.")


if __name__ == "__main__":
    main()
