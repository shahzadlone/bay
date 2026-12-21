#!/usr/bin/env -S python3 -I
"""Verify a Linux preview without executing its host or unpacking its guest."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import stat
import tarfile
import tempfile


def pin(text):
    if not re.fullmatch('[a-f0-9]{64}', text):
        raise argparse.ArgumentTypeError('expected a lowercase SHA-256 digest')
    return text


def check(condition, message):
    if not condition:
        raise ValueError(message)


def verify(path, expected, stage):
    # Authenticate the outer bytes before parsing any archive-controlled data.
    # The release files are also checked while copying, from the same open fd.
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, 'rb') as raw:
        before = os.fstat(fd)
        check(stat.S_ISREG(before.st_mode), 'not a regular archive')
        check(hashlib.file_digest(raw, 'sha256').hexdigest() == expected['archive'], 'archive digest mismatch')
        raw.seek(0)
        manifest = ''.join(f'{expected[name]}  {name}\n' for name in ('bay', 'shell.tar')).encode()
        with tarfile.open(fileobj=raw, mode='r:') as archive:
            for name in ('bay', 'shell.tar', 'SHA256SUMS'):
                item = archive.next()
                check(item and item.name == name and item.type == tarfile.REGTYPE and not item.sparse,
                      f'expected regular {name} in package order')
                with archive.extractfile(item) as data:
                    if name == 'SHA256SUMS':
                        check(item.size == len(manifest) and data.read() == manifest, 'manifest mismatch')
                        continue
                    if stage is None:
                        check(hashlib.file_digest(data, 'sha256').hexdigest() == expected[name],
                              f'{name} digest mismatch')
                        continue
                    digest = hashlib.sha256()
                    with (stage / name).open('xb') as output:
                        while block := data.read(1 << 20):
                            digest.update(block)
                            output.write(block)
                    check(digest.hexdigest() == expected[name], f'{name} digest mismatch')
            check(archive.next() is None, 'unexpected additional member')
        after = os.fstat(fd)
        check((before.st_ctime_ns, before.st_size) == (after.st_ctime_ns, after.st_size), 'archive changed')
    if stage is not None:
        (stage / 'SHA256SUMS').write_bytes(manifest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('archive', type=Path)
    for label in ('archive', 'host', 'guest'):
        parser.add_argument(f'--{label}-sha256', required=True, type=pin)
    parser.add_argument('--out', type=Path, help='publish to a new private directory under a trusted parent')
    args = parser.parse_args()
    expected = {'archive': args.archive_sha256, 'bay': args.host_sha256, 'shell.tar': args.guest_sha256}
    os.umask(0o077)
    try:
        if args.out is None:
            verify(args.archive, expected, None)
        else:
            publish = runpy.run_path(str(Path(__file__).with_name('rust-qemu-image.py')))['publish']
            with tempfile.TemporaryDirectory(dir=args.out.parent) as temp:
                stage = Path(temp) / 'kit'
                stage.mkdir()
                verify(args.archive, expected, stage)
                for name in ('SHA256SUMS', 'shell.tar', 'bay'):
                    (stage / name).chmod(0o500 if name == 'bay' else 0o400)
                publish(stage, args.out)
    except (OSError, ValueError, tarfile.TarError) as error:
        parser.error(str(error))
    print(json.dumps({'sha256': expected, 'extracted': args.out is not None, 'pins_match': True}))


if __name__ == '__main__':
    main()
