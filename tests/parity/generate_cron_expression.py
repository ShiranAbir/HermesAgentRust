"""Generate numeric cron fixtures with croniter 6.2.4 and upstream's wall/fold logic.

Run against croniter==6.2.4 with the standard-library zoneinfo database.
Upstream: 403e21026342e4fb5856fee10926213e10b9e678, cron/jobs.py compute_next_run.
"""
import json
from datetime import datetime
from pathlib import Path
from zoneinfo import ZoneInfo
from croniter import croniter, CroniterBadDateError

cases = [
    ('0 9 * * *', '2026-03-07T14:00:00+00:00', 'America/Toronto'),
    ('30 2 * * *', '2026-03-07T14:00:00+00:00', 'America/Toronto'),
    ('30 1 * * *', '2026-11-01T05:00:00+00:00', 'America/Toronto'),
    ('30 1 * * *', '2026-11-01T06:00:00+00:00', 'America/Toronto'),
    ('*/15 8-18 * * 1-5', '2026-01-02T13:15:15+00:00', 'Asia/Jerusalem'),
    ('0 0 1 * 1', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('0 0 */2 * 1', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('0 0 29 2 *', '2027-01-01T00:00:00+00:00', 'UTC'),
    ('1,31 0-23/3 1/2 * *', '2026-12-31T23:59:59+05:30', 'Asia/Kolkata'),
    ('0 0 * * 1/2', '2026-01-03T00:00:00+00:00', 'UTC'),
    ('0 0 * * 2/5', '2026-01-03T00:00:00+00:00', 'UTC'),
    ('0 0 * * 1-7/2', '2026-01-03T00:00:00+00:00', 'UTC'),
    ('0 9 * * 7', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('0 0 1-31 * */2', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('0 0 */2 * 0-6', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('0 0 *,1 * 1', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('0 0 1 * *,1', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('0 0 31 4 1', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('0 0 31 4 *', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('0 9 * jan,mar *', '2026-02-01T00:00:00+00:00', 'UTC'),
    ('0 9 * jan-mar *', '2026-04-01T00:00:00+00:00', 'UTC'),
    ('0 9 * 1-mar *', '2026-04-01T00:00:00+00:00', 'UTC'),
    ('0 9 * * mon-fri', '2026-01-03T00:00:00+00:00', 'UTC'),
    ('0 9 * * mon/2', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('0 9 * * MON,5', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('0 9 * JAN-MAR *', '2026-04-01T00:00:00+00:00', 'UTC'),
    ('@yearly', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('@annually', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('@monthly', '2026-02-01T00:00:00+00:00', 'UTC'),
    ('@weekly', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('@daily', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('@midnight', '2026-01-01T00:00:00+00:00', 'UTC'),
    ('@hourly', '2026-01-01T00:00:00+00:00', 'UTC'),
    (' @DaIlY ', '2026-01-01T00:00:00+00:00', 'UTC'),
]
def calculate(expr, stamp, name):
    # Upstream parse_schedule strips the user's input before storing croniter's expression.
    expr = expr.strip()
    base = datetime.fromisoformat(stamp)
    zone = ZoneInfo(name)
    it = croniter(expr, base.astimezone(zone).replace(tzinfo=None))
    wall = it.get_next(datetime)
    for _ in range(2):
        for fold in (0, 1):
            candidate = wall.replace(tzinfo=zone, fold=fold)
            if candidate.timestamp() > base.timestamp():
                return candidate.isoformat()
        wall = it.get_next(datetime)
    return wall.replace(tzinfo=zone).isoformat()

out = []
for expr, base, zone in cases:
    try: expected = calculate(expr, base, zone)
    except CroniterBadDateError: expected = None
    out.append(dict(expr=expr, base=base, zone=zone, expected=expected))
Path('crates/runtime/tests/fixtures/cron_expression.json').write_text(json.dumps(out, indent=2) + '\n')
