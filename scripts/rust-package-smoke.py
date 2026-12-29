"""Exercise a verified, privately extracted kit under one resource guard."""
import argparse
import hashlib
import os
from pathlib import Path
import runpy
import subprocess
import sys


def smoke(bay, home):
    env = dict(PATH='/usr/bin:/bin', HOME=str(home), BAY_HOME=str(home / 'state'))

    def run(*args):
        return subprocess.run([bay, *args], cwd=bay.parent, env=env, check=True,
                              stdout=subprocess.PIPE, timeout=60).stdout.rstrip(b'\n')

    # Even the version probe runs only after admission.
    print(run('version').decode(), flush=True)
    owner = run('init')
    if not owner or run('owner') != owner or run('list', '--json') != b'[]':
        raise RuntimeError('fresh extracted registry check failed')
    with (bay.parent / 'shell.tar').open('rb') as image:
        digest = hashlib.file_digest(image, 'sha256').hexdigest()
    if run('image', 'add', '--sha256', digest, 'shell.tar') != digest.encode():
        raise RuntimeError('extracted image digest mismatch')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', required=True, type=Path)
    args = parser.parse_args()
    if not __debug__ or not os.getuid():
        parser.error('run unprivileged without -O')
    os.umask(0o077)
    bay = args.bay.resolve(strict=True)
    safety = runpy.run_path(str(Path(__file__).with_name('rust_rehearsal.py')))
    with safety['rehearsal'](bay, 'bay-package-') as (lab, home):
        smoke(bay, Path(home))
        safety['preflight'](lab)
        source = Path(__file__).with_name('rust-workspaces.py')
        sys.argv = [str(source), '--bay', str(bay)]
        runpy.run_path(str(source), run_name='__main__')
