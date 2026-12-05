"""Compare the numeric cron due-planning fixture with the pinned Python due scan."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from compare_scripted_turn import UPSTREAM

REFERENCE = r'''
import json, os
from datetime import datetime
from pathlib import Path
import cron.jobs as jobs
fixture = json.loads(Path(os.environ['CRON_FIXTURE']).read_text())
jobs._hermes_now = lambda: datetime.fromisoformat(fixture['now'])
due = [j['id'] for j in jobs.get_due_jobs()]
stored = json.loads((Path(os.environ['HERMES_HOME']) / 'cron/jobs.json').read_text())['jobs']
assert due == fixture['due'], (due, fixture['due'])
assert {j['id']: j['next_run_at'] for j in stored} == fixture['stored']
assert jobs._compute_grace_seconds(fixture['cases'][0]['schedule']) == fixture['grace']
'''

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--upstream', required=True, type=Path)
    args = parser.parse_args()
    upstream = args.upstream.resolve(strict=True)
    head = subprocess.check_output(['git', '-C', str(upstream), 'rev-parse', 'HEAD'], text=True).strip()
    assert head == UPSTREAM, head
    fixture_path = Path(__file__).resolve().parents[1] / 'crates/runtime/tests/fixtures/cron_expression_due.json'
    fixture = json.loads(fixture_path.read_text())
    with TemporaryDirectory(prefix='hermes-cron-expression-due-') as tmp:
        home = Path(tmp)
        (home / 'cron').mkdir()
        (home / 'cron/jobs.json').write_text(json.dumps({'jobs': fixture['cases']}))
        env = {key: os.environ[key] for key in ('PATH', 'SYSTEMROOT', 'PYTHONPATH') if key in os.environ}
        env.update(HOME=tmp, USERPROFILE=tmp, HERMES_HOME=tmp, CRON_FIXTURE=str(fixture_path), TZ='UTC')
        subprocess.run([sys.executable, '-c', REFERENCE], cwd=upstream, env=env, check=True, timeout=30)
    print('Rust cron due fixture agrees with the pinned Python due scan.')

if __name__ == '__main__':
    main()
