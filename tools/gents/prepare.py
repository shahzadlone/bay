#!/usr/bin/env -S python3 -I
"""Apply the Bay provider to a new private Gents rc8 checkout, not an installed CLI."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tarfile


HERE = Path(__file__).resolve().parent
SHA256 = '218ac8fcc8ee7290c1a3638d5583c8123929bfd9bd78a531aa82ba96cb4f12c1'


def prepare(archive, destination):
    with archive.open('rb') as stream:
        if hashlib.file_digest(stream, 'sha256').hexdigest() != SHA256:
            raise ValueError('expected the pinned v1.0.0-rc8 source archive')
        stream.seek(0)
        destination.mkdir(mode=0o700)
        with tarfile.open(fileobj=stream, mode='r:gz') as source:
            source.extractall(destination, filter='data')
    root = destination / 'gents-1.0.0-rc8'
    subprocess.run(['patch', '--batch', '--fuzz=0', '-p1', '-i', HERE / 'rc8.patch'],
                   cwd=root, check=True)
    cluster = root / 'crates/gents-eval/src/runner/cluster'
    for name in ('bay.rs', 'node.py'):
        shutil.copyfile(HERE / name, cluster / name)
    return root


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('archive', type=Path)
    parser.add_argument('destination', type=Path)
    args = parser.parse_args()
    os.umask(0o077)
    print(prepare(args.archive, args.destination))
