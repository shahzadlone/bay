#!/usr/bin/env -S python3 -I
"""Exercise a synthetic Bay projection on two network-isolated Q35 guests.

Requires the paired shell boot directory and matching Linux modules. The only
Ethernet link is a socketpair inherited by QEMU, never a tap or host listener.
"""
import argparse
import json
import os
from pathlib import Path
import re
import runpy
import selectors
import shutil
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
sys.dont_write_bytecode = True
sys.path.insert(0, str(ROOT / 'tests/e2e'))
from lab import Lab, digest, require

INIT = b'''#!/bin/sh
set -eu
trap 'echo pair-init-exit=$?; poweroff -f' EXIT
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
mount -t devtmpfs devtmpfs /dev
mount -t proc proc /proc
mount -t sysfs sysfs /sys
exec </dev/ttyS0 >/dev/ttyS0 2>&1
stty -echo
umask 077
ulimit -c 0
for driver in failover net_failover virtio_net; do insmod /$driver.ko; done
case "$(cat /proc/cmdline)" in
    *baylab=sender*) id=1;;
    *baylab=receiver*) id=2;;
    *) exit 1;;
esac
ip link set lo up
ip addr add 192.0.2.$id/30 dev eth0
ip link set eth0 up
ip route
if ip route | grep -q '^default'; then exit 1; fi
test "$(ls -1 /sys/class/net | wc -l)" = 2
mkdir /scratch
chown 1000:1000 /scratch
echo 'proof:x:1000:1000::/scratch:/bin/sh' >> /etc/passwd
cd /scratch
su -s /bin/sh proof -c 'export LD_LIBRARY_PATH=/lab HOME=/scratch BAY_HOME=/scratch/state; exec /probe --ignored --exact transport::tests::guests::projection --nocapture'
if test -x /replica; then
    su -s /bin/sh proof -c 'export LD_LIBRARY_PATH=/lab HOME=/scratch; exec /replica'
fi
echo BAY-PAIR-OK
'''


def assemble(lab, args):
    builder = runpy.run_path(str(ROOT / 'scripts/rust-qemu-image.py'))
    target = lab.root / 'pair.cpio'
    binaries = {'node': args.node, 'probe': args.probe, 'bay': args.bay, 'vera': args.vera}
    if args.replica:
        binaries['replica'] = args.replica
    lab.note('pair-input', binaries={name: digest(path) for name, path in binaries.items()},
             kernel=digest(args.boot / 'kernel'), initrd=digest(lab.image))
    for name in ('libcrypto-awslc.so.1', 'libgcc_s.so.1', 'libc.so.6', 'libm.so.6', 'libseccomp.so.2'):
        binaries['lab/' + name] = Path('/usr/lib') / name
    binaries['lib64/ld-linux-x86-64.so.2'] = Path('/usr/lib64/ld-linux-x86-64.so.2')
    with target.open('xb') as out, lab.image.open('rb') as base:
        shutil.copyfileobj(base, out)
        archive = builder['Newc'](out)
        for name in ['lab', 'lib64']:
            archive.add(name, stat.S_IFDIR | 0o755)
        for name, path in binaries.items():
            with path.open('rb') as src:
                archive.add(name, stat.S_IFREG | 0o555, source=src, size=os.fstat(src.fileno()).st_size)
        for driver in ('failover', 'net_failover', 'virtio_net'):
            module = subprocess.check_output(['modinfo', '-k', args.modules, '-n', driver], text=True).strip()
            data = subprocess.check_output(['zstd', '-dc', module]) if module.endswith('.zst') else Path(module).read_bytes()
            archive.add(driver + '.ko', stat.S_IFREG | 0o400, data=data)
        archive.add('pair-init', stat.S_IFREG | 0o755, data=INIT)
        archive.add('TRAILER!!!', 0)
        out.write(b'\0' * (-out.tell() % 512))
    return target


def boot(lab, args, role, cable, image):
    lab.admit()
    env = {}
    if os.getenv('BAY_QEMU_LIB'):
        env['LD_LIBRARY_PATH'] = os.environ['BAY_QEMU_LIB']
    mac = '01' if role == 'sender' else '02'
    command = [os.getenv('BAY_QEMU', '/usr/bin/qemu-system-x86_64'),
               '-no-user-config', '-nodefaults', '-no-reboot', '-display', 'none',
               '-sandbox', 'on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny',
               '-L', args.boot, '-bios', args.boot / 'bios.bin', '-kernel', args.boot / 'kernel',
               '-machine', 'q35,accel=kvm', '-cpu', 'host', '-m', '1536', '-smp', '2',
               # The native replica and HTTP fixtures coexist only in this
               # bounded, disposable VM. Don't cap the root at half of free RAM.
               '-initrd', image, '-append', f'console=ttyS0 quiet panic=1 rootfstype=ramfs rdinit=/pair-init baylab={role}',
               '-netdev', f'socket,id=wire,fd={cable.fileno()}', '-device',
               f'virtio-net-pci,id=nic,netdev=wire,mac=52:54:00:aa:bb:{mac},romfile=',
               '-serial', 'stdio', '-monitor', 'none']
    if role == 'sender':
        command += ['-qmp', 'unix:lab-monitor,server=on,wait=off']
    return subprocess.Popen(command, cwd=lab.root, env=env, pass_fds=(cable.fileno(),),
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)


def link(lab, up):
    """Use only the sender's private monitor. Confirm the vNIC state inside Linux."""
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as monitor:
        monitor.settimeout(3)
        monitor.connect(str(lab.root / 'lab-monitor'))
        with monitor.makefile('rb') as reply:
            require('QMP' in json.loads(reply.readline(8192)), 'bad monitor greeting')
            for command in [{'execute': 'qmp_capabilities'},
                            {'execute': 'set_link', 'arguments': {'name': 'nic', 'up': up}}]:
                monitor.sendall(json.dumps(command).encode() + b'\n')
                while True:
                    event = json.loads(reply.readline(8192))
                    if 'event' not in event:
                        require('return' in event, f'link transition refused: {event}')
                        break
    lab.note('link', up=up)


class Native:
    """Forward only public peer ids and barriers; compare independent document receipts."""
    def __init__(self, children):
        self.children = children
        self.peers = {}
        self.tickets = {}
        self.checked = False

    def send(self, role, data):
        channel = self.children[role].stdin
        channel.write(data + b'\n')
        channel.flush()

    def handle(self, role, line):
        pin = re.fullmatch(rb'NATIVE ([0-9a-f]{64})', line)
        if pin:
            require(role not in self.peers, 'duplicate native pin')
            self.peers[role] = pin[1]
            if len(self.peers) == 2:
                require(len(set(self.peers.values())) == 2, 'shared identity')
                self.send('sender', self.peers['receiver'])
                self.send('receiver', self.peers['sender'])
        elif line == b'SUBSCRIBED' and role == 'receiver':
            self.send('sender', b'subscribed')
        elif line.startswith(b'CREATED ' if role == 'sender' else b'MERGED '):
            fields = line.split()
            require(role not in self.tickets and len(fields) == 3, 'bad document receipt')
            self.tickets[role] = fields[1:]
            if len(self.tickets) == 2:
                require(self.tickets['sender'] == self.tickets['receiver'], 'document ID or CID mismatch')
                self.send('sender', b'merged')
        elif line == b'RETIRED' and role == 'sender':
            self.send('receiver', b'retired')
        elif line == b'CHECKED' and role == 'receiver':
            require(len(self.tickets) == 2, 'missing native receipts')
            self.send('sender', b'checked')
            self.checked = True
        else:
            return False
        return True


def exchange(lab, processes, replica):
    native = Native(processes) if replica else None
    pins, done, verified = {}, set(), False
    output = {key: b'' for key in processes}
    deadline = time.monotonic() + 45
    with selectors.DefaultSelector() as mux:
        for role, child in processes.items():
            mux.register(child.stdout, selectors.EVENT_READ, role)
        while len(done) < 2:
            events = mux.select(max(0, deadline - time.monotonic()))
            require(events and time.monotonic() < deadline, f'guest timeout: {list(pins)}, {done}')
            for key, _ in events:
                role = key.data
                chunk = os.read(key.fd, 4096)
                require(chunk, f'{role} stopped before completion')
                output[role] += chunk
                require(len(output[role]) < 65536, 'unexpected serial output')
                while b'\n' in output[role]:
                    raw, output[role] = output[role].split(b'\n', 1)
                    line = raw.strip()
                    match = re.fullmatch(rb'PIN ([a-f0-9]{64}) ([a-f0-9]{64}) (\d+)', line)
                    if match:
                        require(role not in pins, 'repeated peer pin')
                        pins[role] = match.groups()
                        if len(pins) == 2:
                            link(lab, False)
                            public, tag, count = pins['sender']
                            require(public != pins['receiver'][0] and 0 < int(count) <= 2048, 'bad pair')
                            for side, peer in [('receiver', public), ('sender', pins['receiver'][0])]:
                                stream = processes[side].stdin
                                stream.write(b' '.join([peer, tag, count]) + b'\n')
                                stream.flush()
                    elif line == b'RECONNECT':
                        require(role == 'sender' and not verified, 'invalid reconnect request')
                        link(lab, True)
                        processes['sender'].stdin.write(b'resume\n')
                        processes['sender'].stdin.flush()
                    elif line.startswith(b'VERIFIED '):
                        require(role == 'receiver' and not verified and line[9:] == pins['sender'][1],
                                'unexpected projection digest')
                        verified = True
                        processes['sender'].stdin.write(b'verified\n')
                        processes['sender'].stdin.flush()
                    elif line == b'BAY-PAIR-OK':
                        require(verified and role not in done and (not native or native.checked),
                                'guest skipped verification')
                        done.add(role)
                        mux.unregister(key.fileobj)
                        break
                    elif line and not (native and native.handle(role, line)):
                        print(role, repr(line[:180]), flush=True)
    for child in processes.values():
        require(child.wait(timeout=6) == 0, 'unclean guest shutdown')


def run(lab, args):
    processes = {}
    try:
        lab.begin_guard()
        require(lab.resources()['available_mib'] > 8192, 'reserve 5 GiB after both boots')
        image = assemble(lab, args)
        left, right = socket.socketpair()
        with left, right:
            for role, cable in [('receiver', left), ('sender', right)]:
                processes[role] = boot(lab, args, role, cable, image)
        exchange(lab, processes, args.replica)
        if args.replica:
            lab.note('native-merge', same_document=True, same_cid=True, stopped_delivery=True)
            print('Native DefraDB.rs replication: matching document and version CID; second write stayed local.')
        lab.admit()
        lab.note('pair-verified', transport='PINC', policy='Vera', projection='DefraDB.rs')
    finally:
        lab.stopping.set()
        if lab.guard:
            lab.guard.join(timeout=3)
        for child in processes.values():
            if child.poll() is None:
                child.kill()
            child.wait(timeout=6)
        lab.log.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'node', 'probe', 'vera', 'boot'):
        parser.add_argument('--' + name, type=lambda p: Path(p).resolve(strict=True), required=True)
    parser.add_argument('--replica', type=lambda p: Path(p).resolve(strict=True),
                        help='also run the pinned native DefraDB P2P fixture')
    parser.add_argument('--modules', required=True, help='kernel release matching boot/kernel')
    parser.add_argument('--in-scope', action='store_true', help=argparse.SUPPRESS)
    args = parser.parse_args()
    require(os.getuid() != 0, 'run without root')
    if not args.in_scope:
        os.execv('/usr/bin/systemd-run', ['systemd-run', '--user', '--scope', '--quiet',
                 '-p', 'MemoryMax=6G', '-p', 'MemorySwapMax=0', '-p', 'TasksMax=256',
                 sys.executable, '-I', __file__, '--in-scope', *sys.argv[1:]])
    args.image, args.scenario, args.work_pilot = args.boot / 'initrd', 'pair', False
    with tempfile.TemporaryDirectory(prefix='bay-pair-', dir='/tmp') as root:
        os.environ['BAY_E2E_RUN_ROOT'] = root
        lab = Lab(args)
        lab.fleet = True
        def interrupted(signum, frame):
            raise RuntimeError(lab.guard_error or f'interrupted: {signum}')
        signal.signal(signal.SIGTERM, interrupted)
        run(lab, args)
        receipt = Path(tempfile.mkdtemp(prefix='pair-proof-', dir=ROOT / '.build'))
        shutil.copyfile(lab.evidence / 'events.jsonl', receipt / 'events.jsonl')
        print('Verified two guest-local stores and one approved PINC projection; guests stopped.')
        print('Saved evidence:', receipt)


if __name__ == '__main__':
    main()
