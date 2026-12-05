"""Generate one-shot/interval missing-next-run fixtures from pinned cron logic.

Pinned upstream: 403e21026342e4fb5856fee10926213e10b9e678,
cron/jobs.py::_recoverable_oneshot_run_at and _recover_missing_next_run.
"""
import json
from datetime import datetime, timedelta, timezone
from pathlib import Path
from zoneinfo import ZoneInfo


cases = [
    {"kind": "once", "now": "2030-01-01T10:00:00+00:00", "zone": "UTC", "run_at": "2030-01-01T09:58:00+00:00", "has_last_run": False},
    {"kind": "once", "now": "2030-01-01T10:00:00+00:00", "zone": "UTC", "run_at": "2030-01-01T09:57:59+00:00", "has_last_run": False},
    {"kind": "once", "now": "2030-01-01T10:00:00+00:00", "zone": "UTC", "run_at": "2030-01-01T11:00:00+00:00", "has_last_run": False},
    {"kind": "once", "now": "2030-01-01T10:00:00+00:00", "zone": "UTC", "run_at": "2030-01-01T11:00:00+00:00", "has_last_run": True},
    {"kind": "once", "now": "2030-01-01T10:00:00+00:00", "zone": "UTC", "run_at": "2030-01-01T11:58:00+02:00", "has_last_run": False},
    {"kind": "once", "now": "2026-11-01T06:30:00+00:00", "zone": "America/Toronto", "run_at": "2026-11-01T01:30:00-04:00", "has_last_run": False},
    {"kind": "once", "now": "2026-11-01T06:30:00+00:00", "zone": "America/Toronto", "run_at": "2026-11-01T01:30:00-05:00", "has_last_run": False},
    {"kind": "once", "now": "2026-03-08T07:32:00+00:00", "zone": "America/Toronto", "run_at": "2026-03-08T02:30:00-05:00", "has_last_run": False},
    {"kind": "interval", "now": "2030-01-01T10:00:00+00:00", "zone": "UTC", "minutes": 30},
    {"kind": "interval", "now": "2026-03-08T01:30:00-05:00", "zone": "America/Toronto", "minutes": 60},
    {"kind": "interval", "now": "2026-11-01T01:30:00-04:00", "zone": "America/Toronto", "minutes": 60},
    {"kind": "interval", "now": "2026-11-01T01:30:00-05:00", "zone": "America/Toronto", "minutes": 60},
]


def recover(case):
    now = datetime.fromisoformat(case["now"])
    zone = ZoneInfo(case["zone"])
    if case["kind"] == "once":
        run_at = datetime.fromisoformat(case["run_at"])
        if case["has_last_run"] or (now.astimezone(timezone.utc) - run_at.astimezone(timezone.utc)).total_seconds() > 120:
            return None
        return run_at.isoformat()
    base = now.astimezone(zone)
    next_run = (base.astimezone(timezone.utc) + timedelta(minutes=case["minutes"])).astimezone(zone)
    return next_run.isoformat()


for case in cases:
    case["expected"] = recover(case)

Path("crates/runtime/tests/fixtures/cron_recovery.json").write_text(
    json.dumps(cases, indent=2) + "\n"
)
