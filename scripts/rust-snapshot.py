#!/usr/bin/env -S python3 -IB
"""W5 Btrfs experiment: only format a new private raw file; never mount on the host.

Use rust-recovery.py's trusted shell boot directory, local btrfs-progs and a
kernel with built-in Btrfs and virtio PCI/block. Run in a guarded user scope.
"""
import argparse
import os
from pathlib import Path
import runpy
import shutil
import signal
import stat
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent
RECOVERY = runpy.run_path(str(HERE / 'rust-recovery.py'))
require = RECOVERY['require']


def boot(lab, args):
    lab.admit()
    # Do not let a concurrent rebuild change the identity printed for a run.
    def stage(source, name):
        path = lab.root / name
        shutil.copyfile(source, path)
        path.chmod(0o400)
        return path, RECOVERY['digest'](path)

    lab.bin, cli_pin = stage(lab.bin, 'cli')
    kernel, kernel_pin = stage(args.kernel, 'kernel')
    # Reuse the offline recovery guest with its glibc loader and GNU cp.
    image = RECOVERY['assemble'](lab, args, None)
    sources = {'snapshot-init': HERE.parent / 'tests/recovery/snapshot.sh',
               'btrfs': Path('/usr/bin/btrfs')}
    for name in ('libuuid.so.1', 'libblkid.so.1', 'libudev.so.1', 'libgcrypt.so.20',
                 'libz.so.1', 'liblzo2.so.2', 'libzstd.so.1', 'libgpg-error.so.0'):
        sources['lab/' + name] = Path('/usr/lib') / name
    with image.open('ab') as out:
        archive = runpy.run_path(str(HERE / 'rust-qemu-image.py'))['Newc'](out)
        for name, path in sources.items():
            with path.open('rb') as source:
                archive.add(name, stat.S_IFREG | 0o555, source=source, size=os.fstat(source.fileno()).st_size)
        archive.add('TRAILER!!!', 0)
        out.write(b'\0' * (-out.tell() % 512))
    disk = lab.root / 'test.raw'
    with disk.open('xb') as stream:
        stream.truncate(768 << 20)
    lab.cmd(['/usr/bin/mkfs.btrfs', '-q', disk])
    sample = lab.admit()
    require(sample['available_mib'] > 6656 and int((lab.cg / 'memory.max').read_text()) // 2**20
            - sample['scope_memory_mib'] > 1536 + 900, 'insufficient guest headroom')
    env = {'LD_LIBRARY_PATH': os.environ['BAY_QEMU_LIB']} if os.getenv('BAY_QEMU_LIB') else {}
    command = [os.getenv('BAY_QEMU', '/usr/bin/qemu-system-x86_64'), '-no-user-config', '-nodefaults',
               '-no-reboot', '-display', 'none', '-nic', 'none', '-monitor', 'none', '-serial', 'stdio',
               '-sandbox', 'on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny',
               '-L', args.boot, '-bios', args.boot / 'bios.bin', '-kernel', kernel,
               '-machine', 'q35,accel=kvm', '-cpu', 'host', '-m', '1536', '-smp', '2', '-initrd', image,
               '-drive', 'if=virtio,format=raw,file=test.raw',
               '-append', 'console=ttyS0 quiet panic=1 rdinit=/snapshot-init']
    print('CLI and kernel:', cli_pin, kernel_pin, flush=True)
    result = subprocess.run(command, cwd=lab.root, env=env, timeout=55, stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    lines = result.stdout.decode(errors='replace').splitlines()
    require(result.returncode == 0 and 'BAY snapshot-complete' in lines and 'snapshot-exit=0' in lines,
            '\n'.join(lines)[-1800:])
    for line in lines:
        if line.startswith('BAY '):
            print(line)
    lab.admit()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'boot', 'kernel'):
        parser.add_argument('--' + name, required=True, type=lambda p: Path(p).resolve(strict=True))
    args = parser.parse_args()
    require(os.getuid() != 0, 'run as an unprivileged user')
    args.image, args.scenario, args.work_pilot = args.boot / 'initrd', 'snapshot', False
    args.reboot = True
    args.guest_omp = args.vault = args.active_writer = args.after_stop = False
    with tempfile.TemporaryDirectory(prefix='bay-snapshot-', dir='/tmp') as root:
        os.environ['BAY_E2E_RUN_ROOT'] = root
        lab = RECOVERY['Lab'](args)
        lab.fleet = True
        def interrupt(*_):
            raise RuntimeError(lab.guard_error or 'interrupted')
        signal.signal(signal.SIGTERM, interrupt)
        try:
            lab.begin_guard()
            boot(lab, args)
        finally:
            lab.stop_guard()
            lab.log.close()
        lab.verify_guard()


if __name__ == '__main__':
    main()
