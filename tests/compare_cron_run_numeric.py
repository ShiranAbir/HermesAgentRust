"""Compare manual cron occurrence validation with the pinned Python guard."""
import argparse
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from compare_scripted_turn import UPSTREAM


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--upstream", required=True, type=Path)
    parser.add_argument("--rust-binary", required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    head = subprocess.check_output(
        ["git", "-C", str(upstream), "rev-parse", "HEAD"], text=True
    ).strip()
    assert head == UPSTREAM, head
    binary = args.rust_binary.resolve(strict=True)
    fixtures = [
        {"expr": "0 12 * * *", "next": "2030-01-01T12:00:00+00:00", "valid": True},
        {"expr": "0 12 * * *", "next": "2030-01-01T13:00:00+00:00", "valid": False},
        {"expr": "*/15 9-17 * * 1-5", "next": "2030-01-07T09:15:00+00:00", "valid": True},
    ]
    reference = r'''
from datetime import datetime
from cron.jobs import _cron_next_run_matches_expr, _ensure_croniter
assert _ensure_croniter(), "pinned croniter is required"
cases = FIXTURES
for item in cases:
    occurrence = datetime.fromisoformat(item["next"])
    matched = _cron_next_run_matches_expr({"kind": "cron", "expr": item["expr"]}, occurrence)
    assert matched is item["valid"], (item, matched)
'''.replace("FIXTURES", repr(fixtures))
    subprocess.run([sys.executable, "-c", reference], cwd=upstream, check=True, timeout=30)
    with TemporaryDirectory(prefix="hermes-cron-run-numeric-") as tmp:
        for index, case in enumerate(fixtures):
            home = Path(tmp) / str(index)
            (home / "cron").mkdir(parents=True)
            (home / "config.yaml").write_text("timezone: UTC\n")
            job = {
                "id": "job",
                "prompt": "synthetic occurrence validation",
                "schedule": {"kind": "cron", "expr": case["expr"]},
                "next_run_at": case["next"],
            }
            (home / "cron" / "jobs.json").write_text(json.dumps({"jobs": [job]}))
            fixture = home / "model.json"
            fixture.write_text('[{"reply":{"type":"text","chunks":["ok"]}}]')
            result = subprocess.run(
                [str(binary), "--state-dir", str(home), "cron", "run", "job",
                 "--fixture", str(fixture), "--confirm-python-scheduler-stopped"],
                capture_output=True,
                text=True,
                timeout=30,
            )
            assert result.returncode == (0 if case["valid"] else 1), (
                case, result.stdout, result.stderr
            )
            if not case["valid"]:
                assert not (home / "sessions.sqlite3").exists(), case
    print("Rust manual cron validation agrees with pinned Python occurrence fixtures.")


if __name__ == "__main__":
    main()
