"""Keep only unsuccessful synthetic exchange fixtures for offline reconciliation."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


@contextmanager
def fixture(prefix, case, directory=None):
    root = Path(tempfile.mkdtemp(prefix=prefix, dir=directory)).absolute()
    try:
        yield root
    except BaseException as error:
        report = {'case': case, 'root': str(root), 'failure': type(error).__name__}
        if isinstance(error, subprocess.TimeoutExpired):
            argv = [os.fsdecode(arg) for arg in error.cmd]
            report.update(deadline_seconds=error.timeout, command=argv, outcome='unknown')
        # stderr may be the only surviving evidence on a temporary mount or
        # a full disk. Never retry a write or run recovery during collection.
        text = json.dumps(report, ensure_ascii=True)
        print(f'Exchange fixture retained; inspect before retry: {text}', file=sys.stderr, flush=True)
        try:
            with (root / 'failure.json').open('x') as stream:
                print(text, file=stream)
        except OSError as exc:
            error.add_note(f'Could not write fixture report: {exc}')
        raise
    else:
        shutil.rmtree(root)
