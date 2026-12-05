"""Generate recurring cron grace fixtures with croniter 6.2.4.

Pinned upstream: 403e21026342e4fb5856fee10926213e10b9e678,
cron/jobs.py::_schedule_cadence_seconds and _compute_grace_seconds.
"""
import json
from datetime import datetime
from pathlib import Path
from zoneinfo import ZoneInfo

from croniter import CroniterBadDateError, croniter


cases = [
    ("* * * * *", "2030-01-01T10:00:00+00:00", "UTC", None),
    ("*/2 * * * *", "2030-01-01T10:00:00+00:00", "UTC", None),
    ("*/4 * * * *", "2030-01-01T10:00:00+00:00", "UTC", None),
    ("*/5 * * * *", "2030-01-01T10:00:00+00:00", "UTC", None),
    ("0 */4 * * *", "2030-01-01T10:00:00+00:00", "UTC", None),
    ("0 */5 * * *", "2030-01-01T10:00:00+00:00", "UTC", None),
    ("0 0 * * *", "2030-01-01T10:00:00+00:00", "UTC", None),
    ("0 9,21 * * *", "2030-01-01T10:00:00+00:00", "UTC", None),
    ("0 9 * * *", "2026-03-07T12:00:00+00:00", "America/Toronto", None),
    ("30 1-3 * * *", "2026-03-08T06:00:00+00:00", "America/Toronto", None),
    ("0 */3 * * *", "2026-03-08T06:00:00+00:00", "America/Toronto", None),
    ("30 1-3 * * *", "2026-11-01T04:00:00+00:00", "America/Toronto", None),
    ("0 */3 * * *", "2026-11-01T04:00:00+00:00", "America/Toronto", None),
    ("30 1-3 * * *", "2026-11-01T05:30:00+00:00", "America/Toronto", None),
    ("30 1-3 * * *", "2026-11-01T06:30:00+00:00", "America/Toronto", None),
    ("0 */3 * * *", "2026-11-01T05:30:00+00:00", "America/Toronto", None),
    ("0 */3 * * *", "2026-11-01T06:30:00+00:00", "America/Toronto", None),
    ("0 0 31 4 *", "2030-01-01T10:00:00+00:00", "UTC", None),
    ("0 0 * * *", "2030-01-01T10:00:00+00:00", "UTC", 0),
    ("0 0 * * *", "2030-01-01T10:00:00+00:00", "UTC", 30),
    ("0 0 * * *", "2030-01-01T10:00:00+00:00", "UTC", 900),
    ("0 0 * * *", "2030-01-01T10:00:00+00:00", "UTC", 86400),
]


def cadence(expr, anchor, zone):
    base = datetime.fromisoformat(anchor).astimezone(ZoneInfo(zone))
    try:
        iterator = croniter(expr, base)
        first = iterator.get_next(datetime)
        second = iterator.get_next(datetime)
        seconds = int((second - first).total_seconds())
        return seconds if seconds > 0 else None
    except (CroniterBadDateError, ValueError, OverflowError):
        return None


fixtures = []
for expr, anchor, zone, override in cases:
    period = cadence(expr, anchor, zone)
    grace = (
        max(override, 120)
        if override is not None
        else max(120, min(period // 2, 7200)) if period else 120
    )
    fixtures.append(
        {
            "expr": expr,
            "anchor": anchor,
            "zone": zone,
            "override_seconds": override,
            "cadence_seconds": period,
            "grace_seconds": grace,
            "runtime_supported": (expr, anchor) not in {
                ("30 1-3 * * *", "2026-03-08T06:00:00+00:00"),
                ("30 1-3 * * *", "2026-11-01T04:00:00+00:00"),
                ("30 1-3 * * *", "2026-11-01T05:30:00+00:00"),
            },
        }
    )

Path("crates/runtime/tests/fixtures/cron_grace.json").write_text(
    json.dumps(fixtures, indent=2) + "\n"
)
