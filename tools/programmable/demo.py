#!/usr/bin/env -S python3 -I
"""Run the bundled managed application on two disposable, offline Bay nodes."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import statistics
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
from host import HERE, Host, encode
from workflow import Grant, build, roundtrip, workflow

GENTS = 'edc72d85f5a1bb1923fc0eca09077a1d9fd92b491e5e42ecb445546c0d882f72'


def options():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', required=True, type=Path)
    parser.add_argument('--gents', required=True, type=Path)
    parser.add_argument('--bwf', required=True, type=Path)
    parser.add_argument('--number', type=int, default=21)
    parser.add_argument('--rounds', type=int, choices=range(1, 11), default=1)
    parser.add_argument('--out', type=Path, help='save the source fixture to a new file and report its SHA-256')
    args = parser.parse_args()
    if not __debug__ or os.geteuid() == 0:
        parser.error('run unprivileged without -O')
    if abs(args.number) > 2**51:
        parser.error('use an integer between -2^51 and 2^51')
    os.umask(0o077)
    args.gents = args.gents.resolve(strict=True)
    args.bay = args.bay.resolve(strict=True)
    args.bwf = args.bwf.resolve(strict=True)
    with args.gents.open('rb') as stream:
        if hashlib.file_digest(stream, 'sha256').hexdigest() != GENTS:
            parser.error('expected the approved Gents 1.0.0-rc8 Linux x86-64 executable')
    return args


def runtime(host, name, gents):
    root = host.base / name
    root.mkdir()
    shutil.copyfile(HERE / 'node.py', root / 'node.py')
    return host.enroll(name, root, '--gents-binary', gents)


def data_draft(host, name, number):
    source = host.base / name
    source.mkdir()
    (source / 'input.json').write_bytes(encode({'n': number}))
    (source / 'input.json').chmod(0o600)
    return host.enroll(name, source)


def execute(host, node, artifact, index, number):
    name = f'data-{index}'
    ident = data_draft(host, name, number)
    with host.connect() as pipe:
        grant = Grant(host, pipe, ident, number)
        start = time.monotonic()
        point = workflow(node, artifact, grant)
        duration = (time.monotonic() - start) * 1000
    # Read through a new host client after the original session has closed.
    with host.connect() as pipe:
        check = Grant(host, pipe, ident, number)
        if check.head != point or (host.base / name / 'result.json').exists():
            raise RuntimeError('unexpected project or history change')
        value = check.read('result.json', {'n': 2 * number})
        check.revoke()
    return dict(output=value, checkpoint=point, elapsed_ms=round(duration, 2))


def exercise(host, args):
    app = shutil.copytree(HERE / 'app', host.base / 'source', symlinks=True)
    with host.resident(runtime(host, 'author', args.gents)) as author:
        original = build(author, app)
    restored, fingerprint = roundtrip(args.bwf, host.base, app, original)
    with host.resident(runtime(host, 'recipient', args.gents)) as node:
        local = build(node, restored)
        if (local['issuer'] == original['issuer'] or local['receipt_id'] == original['receipt_id']
                or local['source_digest'] != original['source_digest']):
            raise ValueError('expected independent verification of the same source')
        # Authorize this freshly verified, bundled application, never an imported receipt.
        results = [execute(host, node, local['artifact_digest'], i, args.number)
                   for i in range(args.rounds)]
    if args.out:
        with args.out.open('xb') as dest:
            dest.write((host.base / 'app.bwf').read_bytes())
    return dict(profile='bay.bwf.plugin-js.1', sha256=fingerprint,
                source=original['source_digest'], author_artifact=original['artifact_digest'],
                local_artifact=local['artifact_digest'], resident_calls=len(results) * 4,
                median_ms=statistics.median(r['elapsed_ms'] for r in results), results=results)


if __name__ == '__main__':
    args = options()
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bw-') as tmp:
        report = exercise(Host(args.bay, Path(tmp)), args)
    print(json.dumps(report, indent=2))
