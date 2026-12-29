#!/usr/bin/env -S python3 -IB
"""Full Process clone control on a private casefold-capable tmpfs, without host mounts.

Use a reviewed Linux x86-64 shell boot kit and Arch-style merged /usr.
The only endpoint is a synthetic Git server on the diskless guest's loopback.
"""
import argparse
import hashlib
import os
from pathlib import Path
import re
import runpy
import shutil
import stat
import subprocess
import sys

HERE = Path(__file__).resolve().parent
Newc = runpy.run_path(str(HERE / 'rust-qemu-image.py'))['Newc']
guarded = runpy.run_path(str(HERE / 'rust_phase_cost.py'))['guarded']


def digest(path):
    with path.open('rb') as source:
        return hashlib.file_digest(source, 'sha256').hexdigest()


def distribution(path, *, executable=False):
    source = path.resolve(strict=True)
    if not any(source.is_relative_to(root) for root in ('/usr/bin', '/usr/lib')):
        raise SystemExit(f'not a distribution file: {path}')
    for directory in source.parents:
        meta = directory.lstat()
        if not stat.S_ISDIR(meta.st_mode) or meta.st_uid or meta.st_mode & 0o022:
            raise SystemExit(f'untrusted distribution directory: {directory}')
    meta = source.lstat()
    if (not stat.S_ISREG(meta.st_mode) or meta.st_uid or meta.st_mode & 0o6022
            or executable and not meta.st_mode & 0o001):
        raise SystemExit(f'untrusted distribution file: {path}')
    return source


def system_files():
    # Only distribution tools, not /etc, user packages, environment or site-packages.
    tools = 'bash bwrap true git socat timeout sleep cp find sort cmp awk cat chattr ip mkdir chown setpriv python3'
    paths = {Path('/usr/bin') / name for name in tools.split()}
    inspector = distribution(Path('/usr/bin/ldd'), executable=True)
    paths.update(Path('/usr/lib/git-core') / name for name in ('git-http-backend', 'git-remote-http'))
    stdlib = Path(f'/usr/lib/python{sys.version_info.major}.{sys.version_info.minor}')
    modules = ('_bisect _blake2 _bz2 _ctypes _decimal _hashlib _heapq _hmac _json _lzma _md5 '
               '_multiprocessing _pickle _posixsubprocess _queue _random _sha1 _sha2 _sha3 _socket '
               '_ssl _struct _uuid _zstd array binascii fcntl grp math mmap pyexpat resource select '
               'termios unicodedata zlib')
    for module in modules.split():
        paths.update((stdlib / 'lib-dynload').glob(module + '.*.so'))
    libraries = {Path('/usr/lib') / name for name in ('libcrypto-awslc.so.1', 'libgcc_s.so.1', 'libseccomp.so.2')}
    for path in sorted(paths):
        source = distribution(path, executable=path.parent.name in ('bin', 'git-core'))
        deps = subprocess.check_output([inspector, source], text=True, timeout=5,
                                       env={'PATH': '/usr/bin', 'LC_ALL': 'C'})
        if 'not found' in deps:
            raise SystemExit(f'incomplete system dependencies for {path}')
        libraries.update(Path('/usr/lib') / Path(name).name for name in re.findall(r'(/[^\s]+) \(0x', deps))
    paths.update(libraries)
    paths.add(Path('/usr/lib64/ld-linux-x86-64.so.2'))
    paths.update(stdlib.glob('*.py'))
    for package in ('encodings', 'collections', 'concurrent', 'ctypes', 'email', 'http', 'html', 'importlib',
                    'json', 'logging', 'multiprocessing', 'pathlib', 're', 'tomllib', 'urllib', 'xml', 'zipfile',
                    'compression', 'asyncio', 'string', 'sysconfig'):
        paths.update((stdlib / package).rglob('*.py'))
    return sorted(paths)


def assemble(args, binary, image):
    with image.open('xb') as out, (args.boot / 'initrd').open('rb') as base:
        shutil.copyfileobj(base, out)
        archive = Newc(out)
        seen = set()

        def directory(name):
            if name and name not in seen:
                directory(name.rpartition('/')[0])
                archive.add(name, stat.S_IFDIR | 0o755)
                seen.add(name)

        def copy(path, name):
            directory(name.rpartition('/')[0])
            with path.open('rb') as source:
                archive.add(name, stat.S_IFREG | 0o555, source=source, size=os.fstat(source.fileno()).st_size)

        copy(HERE.parent / 'tests/recovery/clone-fold.sh', 'clone-fold')
        copy(binary, 'clone-root/bay')
        for name in ('proc', 'dev', 'sys', 'run', 'etc', 'tmp', 'usr/include', 'usr/share', 'var/tmp'):
            directory('clone-root/' + name)
        for path in system_files():
            copy(distribution(path), 'clone-root' + str(path))
        for name, target in [('bin', 'usr/bin'), ('lib', 'usr/lib'), ('lib64', 'usr/lib64'), ('usr/bin/sh', 'bash'),
                             ('usr/bin/git-receive-pack', 'git'), ('usr/bin/git-upload-pack', 'git')]:
            archive.add('clone-root/' + name, stat.S_IFLNK | 0o777, data=target.encode())
        archive.add('clone-root/etc/passwd', stat.S_IFREG | 0o644,
                    data=b'root:x:0:0:root:/:/bin/bash\ndev:x:1000:1000:dev:/tmp:/bin/bash\n')
        archive.add('clone-root/etc/group', stat.S_IFREG | 0o644, data=b'root:x:0:\ndev:x:1000:\n')
        for script in ('rust-clone', 'rust_git_probe', 'rust-restricted', 'rust-rolling', 'rust-workspaces', 'rust_routes'):
            copy(HERE / (script + '.py'), 'clone-root/lab/scripts/' + script + '.py')
        copy(HERE.parent / 'tests/e2e/lab.py', 'clone-root/lab/tests/e2e/lab.py')
        archive.add('TRAILER!!!', 0)
        out.write(b'\0' * (-out.tell() % 512))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'boot', 'kernel'):
        parser.add_argument('--' + name, required=True, type=lambda p: Path(p).resolve(strict=True))
    parser.add_argument('--sha256', required=True)
    args = parser.parse_args()
    if not __debug__ or not os.getuid() or Path(sys.executable).resolve() != Path('/usr/bin/python3').resolve():
        parser.error('use the unprivileged system Python without -O')
    with guarded(args.bay) as lab:
        binary, kernel, image = (lab.root / name for name in ('bay', 'kernel', 'fold.cpio'))
        shutil.copyfile(args.bay, binary)
        if digest(binary) != args.sha256:
            parser.error('unexpected host digest')
        shutil.copyfile(args.kernel, kernel)
        assemble(args, binary, image)
        print('CLI, kernel and assembled initrd:', args.sha256, digest(kernel), digest(image), flush=True)
        sample = lab.admit()
        if sample['available_mib'] <= 6656 or int((lab.cg / 'memory.max').read_text()) // 2**20 - sample['scope_memory_mib'] <= 2436:
            raise SystemExit('insufficient guest headroom')
        env = {'LD_LIBRARY_PATH': os.environ['BAY_QEMU_LIB']} if os.getenv('BAY_QEMU_LIB') else {}
        command = [os.getenv('BAY_QEMU', '/usr/bin/qemu-system-x86_64'), '-no-user-config', '-nodefaults',
                   '-no-reboot', '-display', 'none', '-nic', 'none', '-monitor', 'none', '-serial', 'stdio',
                   '-sandbox', 'on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny',
                   '-L', args.boot, '-bios', args.boot / 'bios.bin', '-kernel', kernel,
                   '-machine', 'q35,accel=kvm', '-cpu', 'host', '-m', '1536', '-smp', '2', '-initrd', image,
                   '-append', 'console=ttyS0 quiet panic=1 rdinit=/clone-fold']
        result = subprocess.run(command, cwd=lab.root, env=env, timeout=100, stdin=subprocess.DEVNULL,
                                stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        lines = result.stdout.decode(errors='replace').splitlines()
        required = {'BAY clone-fold-complete', 'clone-fold-exit=0',
                    'balanced case and Unicode normalization pairs: refused',
                    'restricted case and Unicode normalization pairs: refused'}
        if result.returncode or not required.issubset(lines):
            raise SystemExit('\n'.join(lines)[-2400:] or 'guest did not finish')
        for line in lines:
            if line.startswith(('sha1 ', 'sha256 ', 'balanced ', 'restricted ')):
                print(line)
        lab.admit()


if __name__ == '__main__':
    main()
