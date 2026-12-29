#!/usr/bin/env -S python3 -I
"""Verify a Linux preview without executing its host or unpacking its guest."""
import argparse
from contextlib import ExitStack
import hashlib
import json
import os
from pathlib import Path
import re
import runpy
import stat
import subprocess
import tarfile
import tempfile


def pin(text):
    if not re.fullmatch('[a-f0-9]{64}', text):
        raise argparse.ArgumentTypeError('expected a lowercase SHA-256 digest')
    return text


def check(condition, message):
    if not condition:
        raise ValueError(message)


def signed_archive(raw, signer, allowed, signature):
    # Give OpenSSH only pinned regular files, never a private key or an agent.
    with ExitStack() as stack:
        def pin_file(path, limit, trusted=False):
            fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
            stack.callback(os.close, fd)
            info = os.fstat(fd)
            check(stat.S_ISREG(info.st_mode) and 0 < info.st_size <= limit, 'invalid signature input')
            if trusted:
                check(info.st_uid in (0, os.getuid()) and not info.st_mode & 0o022,
                      'expected operator-controlled allowed signers')
            return fd

        keys = pin_file(allowed, 1 << 20, trusted=True)
        sig = pin_file(signature, 64 << 10)
        result = subprocess.run(
            ['/usr/bin/ssh-keygen', '-Y', 'verify', '-n', 'bay-preview-linux-x86_64-v1',
             '-I', signer, '-f', f'/proc/self/fd/{keys}', '-s', f'/proc/self/fd/{sig}'],
            pass_fds=(keys, sig), stdin=raw, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            env={'LC_ALL': 'C'}, cwd='/', timeout=30)
        check(result.returncode == 0, 'archive signature or signer refused')


def verify(path, expected, stage, auth):
    # Authenticate the outer bytes before parsing any archive-controlled data.
    # The release files are also checked while copying, from the same open fd.
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, 'rb') as raw:
        before = os.fstat(fd)
        check(stat.S_ISREG(before.st_mode), 'not a regular archive')
        check(hashlib.file_digest(raw, 'sha256').hexdigest() == expected['archive'], 'archive digest mismatch')
        raw.seek(0)
        if auth:
            signed_archive(raw, *auth)
            raw.seek(0)
        manifest = ''.join(f'{expected[name]}  {name}\n' for name in ('bay', 'shell.tar')).encode()
        sizes = {}
        with tarfile.open(fileobj=raw, mode='r:') as archive:
            for name in ('bay', 'shell.tar', 'SHA256SUMS'):
                item = archive.next()
                check(item and item.name == name and item.type == tarfile.REGTYPE and not item.sparse,
                      f'expected regular {name} in package order')
                sizes[name] = item.size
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
    return manifest, sizes


def private_directory(path):
    info = path.lstat()
    check(stat.S_ISDIR(info.st_mode) and info.st_uid == os.getuid()
          and stat.S_IMODE(info.st_mode) == 0o700 and path.resolve(strict=True) == path.absolute(),
          'expected a private 0700 directory without aliases')
    return info


def check_extraction(path, expected, manifest, sizes):
    # Check the complete published layout, never using its own manifest
    # as a source of trusted pins. Hold names against one open directory.
    path = path.absolute()
    parent = private_directory(path.parent)
    root = private_directory(path)
    flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK
    pins = {'bay': expected['bay'], 'shell.tar': expected['shell.tar'],
            'SHA256SUMS': hashlib.sha256(manifest).hexdigest()}

    def unchanged(before, after):
        return (os.path.samestat(before, after) and before.st_ctime_ns == after.st_ctime_ns
                and before.st_size == after.st_size)

    with ExitStack() as stack:
        directory = os.open(path, flags | os.O_DIRECTORY)
        stack.callback(os.close, directory)
        check(unchanged(root, os.fstat(directory)), 'extraction changed')
        with os.scandir(directory) as entries:
            check(all(entry.name in pins for entry in entries), 'unexpected extraction entry')
        opened = {}
        for name, digest in pins.items():
            info = os.stat(name, dir_fd=directory, follow_symlinks=False)
            mode = 0o500 if name == 'bay' else 0o400
            check(stat.S_ISREG(info.st_mode) and info.st_uid == os.getuid()
                  and info.st_nlink == 1 and stat.S_IMODE(info.st_mode) == mode,
                  f'expected private regular {name} with mode {mode:o}')
            check(info.st_size == sizes[name], f'extracted {name} size mismatch')
            fd = os.open(name, flags, dir_fd=directory)
            stream = stack.enter_context(os.fdopen(fd, 'rb'))
            check(unchanged(info, os.fstat(fd)), f'extracted {name} changed')
            check(hashlib.file_digest(stream, 'sha256').hexdigest() == digest, f'extracted {name} mismatch')
            opened[name] = info
        for name, info in opened.items():
            check(unchanged(info, os.stat(name, dir_fd=directory, follow_symlinks=False)),
                  f'extracted {name} changed')
        check(unchanged(root, private_directory(path)) and os.path.samestat(parent, private_directory(path.parent)),
              'extraction changed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('archive', type=Path)
    for label in ('archive', 'host', 'guest'):
        parser.add_argument(f'--{label}-sha256', required=True, type=pin)
    output = parser.add_mutually_exclusive_group()
    output.add_argument('--out', type=Path, help='publish to a new private directory under a trusted parent')
    output.add_argument('--check-dir', type=Path, help='also verify an existing private extraction, read only')
    parser.add_argument('--signer', help='expected OpenSSH allowed-signers principal')
    parser.add_argument('--allowed-signers', type=Path, help='independently trusted OpenSSH policy file')
    parser.add_argument('--signature', type=Path, help='detached OpenSSH signature over the entire archive')
    args = parser.parse_args()
    auth = (args.signer, args.allowed_signers, args.signature)
    if any(v is not None for v in auth):
        if not all(auth) or not re.fullmatch(r'[a-zA-Z0-9][a-zA-Z0-9@._+-]{0,253}', args.signer):
            parser.error('supply --signature, --allowed-signers and one literal --signer together')
    else:
        auth = None
    expected = {'archive': args.archive_sha256, 'bay': args.host_sha256, 'shell.tar': args.guest_sha256}
    os.umask(0o077)
    try:
        if args.out is None:
            manifest, sizes = verify(args.archive, expected, None, auth)
            if args.check_dir is not None:
                check_extraction(args.check_dir, expected, manifest, sizes)
        else:
            publish = runpy.run_path(str(Path(__file__).with_name('rust-qemu-image.py')))['publish']
            private_directory(args.out.parent)
            with tempfile.TemporaryDirectory(dir=args.out.parent) as temp:
                stage = Path(temp) / 'kit'
                stage.mkdir()
                verify(args.archive, expected, stage, auth)
                for name in ('SHA256SUMS', 'shell.tar', 'bay'):
                    (stage / name).chmod(0o500 if name == 'bay' else 0o400)
                publish(stage, args.out)
    except (OSError, ValueError, tarfile.TarError, subprocess.TimeoutExpired) as error:
        parser.error(str(error))
    print(json.dumps({'sha256': expected, 'extracted': args.out is not None, 'pins_match': True,
                      'checked_directory': args.check_dir is not None, 'verified_signer': args.signer}))


if __name__ == '__main__':
    main()
