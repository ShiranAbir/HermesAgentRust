"""Compare profile-local Rust skills listing metadata with pinned Python discovery."""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from compare_scripted_turn import UPSTREAM, check_equal

REFERENCE = r'''
import json, os
from pathlib import Path
from agent.skill_utils import TIER_LOCAL
from tools.skills_tool import _skill_catalog
root = Path(os.environ["HERMES_HOME"]) / "skills"
skills = []
for item in _skill_catalog(skip_disabled=True):
    if item["tier"] != TIER_LOCAL or not item.get("load_name"):
        continue
    skills.append({
        "name": item["load_name"],
        "description": item["description"],
        "category": item["category"],
        "path": Path(item["path"]).parent.relative_to(root).as_posix(),
    })
skills.sort(key=lambda item: (item["category"] or "", item["name"], item["path"]))
print(json.dumps(skills, sort_keys=True))
'''

FIXTURES = {
    "writing/drafting": "---\nname: Draft Helper\ndescription: Writes concise drafts.\n---\n# Instructions\nDo the task.\n",
    "research/reporter": "---\nname: reporter\n---\n# Reporter\nSummarizes sources.\n",
    "single": "# Simple\nA short skill description.\n",
}


def run(*args, **kwargs):
    return subprocess.check_output(
        [str(arg) for arg in args], text=True, timeout=30, **kwargs,
    ).strip()


def write_fixtures(root):
    for relative, content in FIXTURES.items():
        directory = root / relative
        directory.mkdir(parents=True)
        (directory / "SKILL.md").write_text(content, encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    binary = args.rust_binary.resolve(strict=True)
    check_equal("upstream HEAD", run("git", "-C", upstream, "rev-parse", "HEAD"), UPSTREAM)

    with TemporaryDirectory(prefix="hermes-skills-list-") as directory:
        temp = Path(directory)
        python_home, rust_home = temp / "python", temp / "rust"
        python_profile = python_home / "profiles" / "work"
        python_profile.mkdir(parents=True)
        rust_home.mkdir()
        run(binary, "--state-dir", rust_home, "profile", "create", "work")
        write_fixtures(python_profile / "skills")
        write_fixtures(rust_home / "profiles" / "work" / "skills")
        env = {key: os.environ[key] for key in ("PATH", "SYSTEMROOT") if key in os.environ}
        env.update(HERMES_HOME=str(python_profile), HOME=str(python_home), USERPROFILE=str(python_home))
        expected = json.loads(run(sys.executable, "-c", REFERENCE, cwd=upstream, env=env))
        actual = json.loads(run(binary, "--state-dir", rust_home, "-p", "work", "skills", "list", "--json"))
        check_equal("profile-local skills metadata", actual, expected)
        assert not (rust_home / "skills").exists(), "Rust listing escaped the selected profile"
    print("Rust skills list metadata agrees with pinned Python discovery fixtures.")


if __name__ == "__main__":
    main()
