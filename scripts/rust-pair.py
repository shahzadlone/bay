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
if test -x /usr/bin/bwrap && test "${1:-}" != switched; then
    # Process sandboxes need a pivotable root, not initial ramfs.
    mount -t tmpfs -o size=640m tmpfs /mnt
    for path in /*; do
        test "$path" = /mnt || cp -a "$path" /mnt/
    done
    exec switch_root /mnt /pair-init switched
fi
mount -t devtmpfs devtmpfs /dev
mount -t proc proc /proc
mount -t sysfs sysfs /sys
exec </dev/ttyS0 >/dev/ttyS0 2>&1
stty -echo
umask 077
ulimit -c 0
for driver in failover net_failover virtio_net; do insmod /$driver.ko; done
case "$(cat /proc/cmdline)" in
    *baylab=sender*) id=1; role=sender;;
    *baylab=receiver*) id=2; role=receiver;;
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
if test -x /usr/bin/bwrap; then
    /ldconfig -X -i -f /dev/null /lab
    mkdir -m 755 -p /usr/include
    # Keep Alpine's musl build outside the Process barrier's merged /usr.
    mv /usr/lib/libncursesw.so.6* /lib/
    mv /usr/lib64/libncursesw.so.6 /usr/lib/
fi
if test -x /accounts-test; then
    mount -t cgroup2 none /sys/fs/cgroup
    mkdir -p /dev/pts
    mount -t devpts -o mode=0620,ptmxmode=0666 devpts /dev/pts
    group=/sys/fs/cgroup/owner
    mkdir "$group"
    chown 1101:1101 "$group" "$group/cgroup.procs" "$group/cgroup.threads"
    mkdir /accounts
    mount -t tmpfs -o size=128m,mode=0711 tmpfs /accounts
    cd /accounts
    echo 'bayowner:x:1101:1101::/accounts/operator:/bin/sh' >> /etc/passwd
    echo 'bayother:x:1102:1102::/accounts/builder:/bin/sh' >> /etc/passwd
    mkdir operator builder operator-state builder-state
    chown 1101:1101 operator operator-state
    chown 1102:1102 builder builder-state
    # Only the trusted operator enters the delegated subtree.
    echo $$ > "$group/cgroup.procs"
    su -s /bin/sh bayowner -c 'exec /accounts-test prepare'
    echo $$ > /sys/fs/cgroup/cgroup.procs
    workspace=$(cat operator/identity)
    test "${#workspace}" = 36
    case "$workspace" in *[!0-9a-f-]*) exit 1;; esac
    su -s /bin/sh bayother -c "exec /accounts-test separate $workspace" </dev/null
    echo $$ > "$group/cgroup.procs"
    su -s /bin/sh bayowner -c "exec /accounts-test verify $workspace"
    echo $$ > /sys/fs/cgroup/cgroup.procs
    cd /scratch
    umount /accounts
    echo ACCOUNTS-OK
fi
if test -x /replica; then
    su -s /bin/sh proof -c 'export LD_LIBRARY_PATH=/lab HOME=/scratch; exec /replica'
fi
if test -x /placement; then
    mkdir /placement-home
    chown 1000:1000 /placement-home
    cd /placement-home
    su -s /bin/sh proof -c 'export LD_LIBRARY_PATH=/lab HOME=/placement-home; exec /placement'
fi
if test -x /status; then
    cp -p /bin/busybox /usr/bin/busybox
    ln -s busybox /usr/bin/sh
    cp -p /lib/ld-musl-x86_64.so.1 /usr/lib/
    ln -sf ld-musl-x86_64.so.1 /usr/lib/libc.musl-x86_64.so.1
    # Reserve a separate bounded volume for the registry.
    mkdir /status-home
    mount -t tmpfs -o size=384m,mode=0700,uid=1000,gid=1000 tmpfs /status-home
    cd /status-home
    echo STATUS clock
    IFS= read -r now
    date -u -s "$now" >/dev/null
    su -s /bin/sh proof -c "exec /status $role"
fi
echo BAY-PAIR-OK
'''


def assemble(lab, args):
    builder = runpy.run_path(str(ROOT / 'scripts/rust-qemu-image.py'))
    target = lab.root / 'pair.cpio'
    binaries = {'node': args.node, 'probe': args.probe, 'bay': args.bay, 'vera': args.vera}
    if args.accounts:
        binaries['accounts-test'] = ROOT / 'tests/pair/accounts.sh'
        for name in ('cp', 'true'):
            binaries['usr/bin/' + name] = Path('/usr/bin') / name
        for name in ('libacl.so.1', 'libattr.so.1'):
            binaries['lab/' + name] = Path('/usr/lib') / name
    if args.replica:
        binaries['replica'] = args.replica
    if args.placement:
        binaries['placement'] = args.placement
    if args.pinc:
        binaries.update(pinc=args.pinc, status=ROOT / 'tests/pair/status.sh')
    if args.pinc or args.accounts:
        binaries['ldconfig'] = Path('/usr/bin/ldconfig')
        for name in ('bwrap', 'bash'):
            binaries['usr/bin/' + name] = Path('/usr/bin') / name
        for name in ('libcap.so.2', 'libgcc_s.so.1', 'libreadline.so.8', 'libc.so.6'):
            binaries['usr/lib/' + name] = Path('/usr/lib') / name
        for name in ('libncursesw.so.6', 'ld-linux-x86-64.so.2'):
            binaries['usr/lib64/' + name] = Path('/usr/lib') / name
    lab.note('pair-input', binaries={name: digest(path) for name, path in binaries.items()},
             kernel=digest(args.boot / 'kernel'), initrd=digest(lab.image))
    # Linux holds the archive and its expanded ramfs simultaneously during
    # early boot, before it can kill any process to reclaim memory.
    payload = lab.image.stat().st_size + sum(path.stat().st_size for path in binaries.values())
    require(payload <= 560 * 1024**2,
            'oversized guest bundle; strip debug symbols from private copies of the probe and helpers')
    for name in ('libcrypto-awslc.so.1', 'libgcc_s.so.1', 'libc.so.6', 'libm.so.6', 'libseccomp.so.2'):
        binaries['lab/' + name] = Path('/usr/lib') / name
    binaries['lib64/ld-linux-x86-64.so.2'] = Path('/usr/lib64/ld-linux-x86-64.so.2')
    with target.open('xb') as out, lab.image.open('rb') as base:
        shutil.copyfileobj(base, out)
        archive = builder['Newc'](out)
        for name in ['lab', 'lib64']:
            archive.add(name, stat.S_IFDIR | 0o755)
        if args.pinc or args.accounts:
            archive.add('usr/lib64', stat.S_IFDIR | 0o755)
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
    placement = ' bayplacement=1' if args.placement else ''
    command = [os.getenv('BAY_QEMU', '/usr/bin/qemu-system-x86_64'),
               '-no-user-config', '-nodefaults', '-no-reboot', '-display', 'none',
               '-sandbox', 'on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny',
               '-L', args.boot, '-bios', args.boot / 'bios.bin', '-kernel', args.boot / 'kernel',
               '-machine', 'q35,accel=kvm', '-cpu', 'host', '-m', '1536', '-smp', '2',
               # The native replica and HTTP fixtures coexist only in this
               # bounded, disposable VM. Don't cap the root at half of free RAM.
               '-initrd', image, '-append',
               f'console=ttyS0 quiet panic=1 rootfstype=ramfs rdinit=/pair-init baylab={role}{placement}',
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


def send(children, role, data):
    channel = children[role].stdin
    channel.write(data + b'\n')
    channel.flush()


class Status:
    """Relay public pins and readiness, never the signed request or answer."""
    expected = ['unknown', 'clean', 'dirty', 'clean', 'unknown']
    def __init__(self, children):
        self.children = children
        self.clocks = set()
        self.paused = set()
        self.peers = {}
        self.revoked = set()
        self.observations = []
        self.requests = set()

    def handle(self, role, line):
        if line == b'STATUS clock':
            require(role not in self.clocks, 'duplicate clock request')
            self.clocks.add(role)
            if len(self.clocks) == 2:
                now = time.strftime('%Y-%m-%d %H:%M:%S', time.gmtime()).encode()
                for side in self.children:
                    send(self.children, side, now)
        elif line.startswith(b'STATUS identity '):
            identity = json.loads(line.removeprefix(b'STATUS identity '))
            fields = identity['workspace'], identity['peer_key'], identity['pinc_key']
            require(role not in self.peers and
                    re.fullmatch(r'[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}', fields[0]) and
                    all(re.fullmatch('[0-9a-f]{64}', key) for key in fields[1:]), 'bad status identity')
            self.peers[role] = fields
            if len(self.peers) == 2:
                require(all(a != b for a, b in zip(*self.peers.values())), 'shared status identity')
                for side, other in [('sender', 'receiver'), ('receiver', 'sender')]:
                    send(self.children, side, ' '.join(self.peers[other]).encode())
        elif line == b'STATUS ready' and role == 'receiver':
            send(self.children, 'sender', b'ready')
        elif line == b'STATUS listening' and role == 'sender':
            send(self.children, 'receiver', b'listening')
        elif line.startswith(b'STATUS receipt ') and role == 'receiver':
            receipt = json.loads(line.removeprefix(b'STATUS receipt '))
            require(set(receipt) == {'source', 'channel', 'request', 'observed_at', 'expires_at', 'status'}
                    and receipt['source'] == self.peers['sender'][0] and receipt['channel'] == 'work'
                    and receipt['request'] not in self.requests
                    and 0 < receipt['expires_at'] - receipt['observed_at'] <= 120
                    and b'private-marker' not in line, 'wrong peer, duplicate, stale or expanded receipt')
            self.requests.add(receipt['request'])
            self.observations.append(receipt['status'])
            require(self.observations == self.expected[:len(self.observations)],
                    f'incorrect status sequence: {self.observations}')
        elif line == b'STATUS paused':
            require(role not in self.paused and (role == 'sender' or self.observations == self.expected),
                    'missing status receipt or repeated pause')
            self.paused.add(role)
        elif line == b'STATUS revoked':
            require(role in self.paused and role not in self.revoked,
                    'missing status receipt or repeated revocation')
            self.revoked.add(role)
        else:
            raise RuntimeError(f'unexpected status event from {role}')


class Native:
    """Forward only public peer ids and barriers; compare independent document receipts."""
    def __init__(self, children):
        self.children = children
        self.peers = {}
        self.tickets = {}
        self.checked = False

    def handle(self, role, line):
        pin = re.fullmatch(rb'NATIVE ([0-9a-f]{64})', line)
        if pin:
            require(role not in self.peers, 'duplicate native pin')
            self.peers[role] = pin[1]
            if len(self.peers) == 2:
                require(len(set(self.peers.values())) == 2, 'shared identity')
                send(self.children, 'sender', self.peers['receiver'])
                send(self.children, 'receiver', self.peers['sender'])
        elif line == b'SUBSCRIBED' and role == 'receiver':
            send(self.children, 'sender', b'subscribed')
        elif line.startswith(b'CREATED ' if role == 'sender' else b'MERGED '):
            fields = line.split()
            require(role not in self.tickets and len(fields) == 3, 'bad document receipt')
            self.tickets[role] = fields[1:]
            if len(self.tickets) == 2:
                require(self.tickets['sender'] == self.tickets['receiver'], 'document ID or CID mismatch')
                send(self.children, 'sender', b'merged')
        elif line == b'RETIRED' and role == 'sender':
            send(self.children, 'receiver', b'retired')
        elif line == b'CHECKED' and role == 'receiver':
            require(len(self.tickets) == 2, 'missing native receipts')
            send(self.children, 'sender', b'checked')
            self.checked = True
        else:
            return False
        return True


class Placement:
    """Pin one ephemeral pair. Never relay an assignment, lease or result."""
    def __init__(self, lab, children):
        self.lab = lab
        self.children = children
        self.pins = {}
        self.phase = 'pin'
        self.reports = {}
        self.complete = set()

    def handle(self, role, line):
        pin = re.fullmatch(rb'PLACEMENT pin ([0-9a-f]{64})', line)
        if pin:
            require(self.phase == 'pin' and role not in self.pins, 'repeated placement pin')
            self.pins[role] = pin[1]
            if len(self.pins) == 2:
                require(self.pins['sender'] != self.pins['receiver'], 'shared placement identity')
                send(self.children, 'receiver', self.pins['sender'])
                send(self.children, 'sender', self.pins['receiver'])
                self.phase = 'assigned'
        elif line == b'PLACEMENT isolate' and role == 'sender' and self.phase == 'assigned':
            link(self.lab, False)
            send(self.children, role, b'down')
            self.phase = 'isolated'
        elif line == b'PLACEMENT expired' and role == 'sender' and self.phase == 'isolated':
            link(self.lab, True)
            send(self.children, role, b'up')
            self.phase = 'reconnected'
        elif line == b'PLACEMENT complete':
            require(role in self.reports and role not in self.complete, 'missing placement proof')
            self.complete.add(role)
        else:
            expected = {'sender': b'PLACEMENT recovered 2 3 fresh-reader', 'receiver': b'PLACEMENT worker 2 2 2 2 2'}
            require(self.phase == 'reconnected' and role not in self.reports and line == expected[role],
                    f'unexpected placement evidence from {role}')
            self.reports[role] = line.decode()
            self.lab.note('placement-receipt', role=role, report=self.reports[role])


def exchange(lab, processes, args):
    native = Native(processes) if args.replica else None
    placement = Placement(lab, processes) if args.placement else None
    status = Status(processes) if args.pinc else None
    pins, done, verified = {}, set(), False
    accounts = {}
    output = {key: b'' for key in processes}
    deadline = time.monotonic() + (90 if status else 45)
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
                                send(processes, side, b' '.join([peer, tag, count]))
                    elif line == b'RECONNECT':
                        require(role == 'sender' and not verified, 'invalid reconnect request')
                        link(lab, True)
                        send(processes, 'sender', b'resume')
                    elif line.startswith(b'VERIFIED '):
                        require(role == 'receiver' and not verified and line[9:] == pins['sender'][1],
                                'unexpected projection digest')
                        verified = True
                        send(processes, 'sender', b'verified')
                    elif line.startswith(b'ACCOUNTS-'):
                        require(args.accounts and verified, 'unexpected account stage')
                        previous = accounts.get(role)
                        if line == b'ACCOUNTS-DETACH' and previous is None:
                            processes[role].stdin.write(b'\x1d')
                            processes[role].stdin.flush()
                        elif line == b'ACCOUNTS-REJOIN' and previous == b'ACCOUNTS-DETACH':
                            send(processes, role, b'resume')
                        elif line == b'ACCOUNTS-WRITTEN' and previous == b'ACCOUNTS-REJOIN':
                            processes[role].stdin.write(b'\x1d')
                            processes[role].stdin.flush()
                        else:
                            require(line == b'ACCOUNTS-OK' and previous == b'ACCOUNTS-WRITTEN',
                                    'unexpected account verification')
                        accounts[role] = line
                    elif placement and line.startswith(b'PLACEMENT '):
                        require(verified and (not native or native.checked), 'premature placement stage')
                        placement.handle(role, line)
                    elif status and line.startswith(b'STATUS '):
                        require(verified and (not native or native.checked)
                                and (not placement or role in placement.complete), 'premature status stage')
                        status.handle(role, line)
                    elif line == b'BAY-PAIR-OK':
                        require(verified and role not in done and (not native or native.checked)
                                and (not args.accounts or accounts.get(role) == b'ACCOUNTS-OK')
                                and (not placement or role in placement.complete)
                                and (not status or role in status.revoked),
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
        exchange(lab, processes, args)
        if args.accounts:
            lab.note('separate-accounts', guests=2, own_registry='verified',
                     other_registry='refused', original='unchanged', draft='verified',
                     supervisor='same-scope', foreign_socket='inaccessible', stopped=True,
                     primary='detached-rejoined', writer_detaches=2)
            print('Two guest accounts per kernel: private originals, Drafts and histories checked.')
        if args.replica:
            lab.note('native-merge', same_document=True, same_cid=True, stopped_delivery=True)
            print('Native DefraDB.rs replication: matching document and version CID; second write stayed local.')
        if args.placement:
            lab.note('vm-placement', transport='PINC', worker_restart='SIGKILL', expired=1,
                     decision_writer='SIGKILL', verified_from_disk=True, verifier='fresh-process-job-pin',
                     reservations=2, pre_dispatch_heartbeats=2, unreserved='denied', accepted_epoch=2,
                     executions=2, cached=2, committed=1, revoked='denied',
                     lost_acknowledgments=['retire', 'revoke'], reconciled=2)
            print('VM-only placement: recovered one grade (3/4) after worker loss, expiry and decision-writer loss.')
        if args.pinc:
            lab.note('direct-status', observations=Status.expected, automatic_sends=0,
                     wrong_helper='denied', paused='denied', waiting_listener='closed',
                     after_revocation='denied')
            print('Approved peer polls:', ', '.join(Status.expected),
                  '· waiting listener closed; wrong helper, paused and revoked channels refused.')
        lab.admit()
        lab.note('pair-verified', transport='PINC', policy='Vera', projection='DefraDB.rs')
    finally:
        lab.stop_guard()
        for child in processes.values():
            if child.poll() is None:
                child.kill()
            child.wait(timeout=6)
        lab.log.close()
    lab.verify_guard()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'node', 'probe', 'vera', 'boot'):
        parser.add_argument('--' + name, type=lambda p: Path(p).resolve(strict=True), required=True)
    parser.add_argument('--replica', type=lambda p: Path(p).resolve(strict=True),
                        help='also run the pinned native DefraDB P2P fixture')
    parser.add_argument('--pinc', type=lambda p: Path(p).resolve(strict=True),
                        help='also exercise one-shot peer status with this bay-pinc helper')
    parser.add_argument('--placement', type=lambda p: Path(p).resolve(strict=True),
                        help='opt into the synthetic VM-only scheduling drill with this bay-placement binary')
    parser.add_argument('--accounts', action='store_true',
                        help='also verify separate unprivileged registry owners inside each guest')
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
