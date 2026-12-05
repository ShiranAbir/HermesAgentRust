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
from agent.skill_utils import TIER_LOCAL, get_disabled_skill_names
from tools.skills_tool import _skill_catalog
root = Path(os.environ["HERMES_HOME"]) / "skills"
skills = []
for item in _skill_catalog(skip_disabled=True):
    if item["tier"] != TIER_LOCAL or not item.get("load_name"):
        continue
    name = item["load_name"]
    enabled = name not in get_disabled_skill_names()
    skills.append({
        "name": name,
        "description": item["description"],
        "category": item["category"],
        "path": Path(item["path"]).parent.relative_to(root).as_posix(),
        "enabled": enabled,
    })
skills.sort(key=lambda item: (item["category"] or "", item["name"], item["path"]))
source_filter = os.environ.get("SKILLS_SOURCE", "all")
enabled_only = os.environ.get("SKILLS_ENABLED_ONLY") == "1"
if source_filter in ("hub", "builtin"):
    skills = []
if enabled_only:
    skills = [skill for skill in skills if skill["enabled"]]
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
        config = (
            "skills:\n"
            "  disabled: [Draft Helper]\n"
            "  platform_disabled:\n"
            "    hermes-test: [single]\n"
        )
        (python_profile / "config.yaml").write_text(config, encoding="utf-8")
        (rust_home / "profiles" / "work" / "config.yaml").write_text(config, encoding="utf-8")
        env = {key: os.environ[key] for key in ("PATH", "SYSTEMROOT") if key in os.environ}
        env.update(
            HERMES_HOME=str(python_profile), HOME=str(python_home), USERPROFILE=str(python_home),
            HERMES_PLATFORM="hermes-test",
        )
        for source, enabled_only in [("all", False), ("local", False), ("hub", False),
                                     ("builtin", False), ("all", True)]:
            py_env = dict(env, SKILLS_SOURCE=source, SKILLS_ENABLED_ONLY="1" if enabled_only else "0")
            expected = json.loads(run(sys.executable, "-c", REFERENCE, cwd=upstream, env=py_env))
            rust_env = {key: value for key, value in env.items() if key in ("PATH", "SYSTEMROOT", "HERMES_PLATFORM")}
            args = [binary, "--state-dir", rust_home, "-p", "work", "skills", "list", "--source", source]
            if enabled_only:
                args.append("--enabled-only")
            args.append("--json")
            actual = json.loads(run(*args, env=rust_env))
            check_equal(f"profile-local skills source={source} enabled_only={enabled_only}", actual, expected)
        assert not (rust_home / "skills").exists(), "Rust listing escaped the selected profile"
    print("Rust skills list metadata agrees with pinned Python discovery fixtures.")


if __name__ == "__main__":
    main()
