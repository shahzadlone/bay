#!/usr/bin/env -S python3 -I
"""Build .build/rust-guest-image/shell.tar (Linux/amd64 Docker-save).

Use Python >=3.11, curl, the repo's Rust toolchain and a trusted PATH. For
rustup set RUSTUP_HOME explicitly and install x86_64-unknown-linux-musl.
Run with --fetch once online, then without arguments to build offline.

This is a runtime image: overlay verified APK payloads, not an apk-managed
installation. No package scripts, build daemon, root or guest boot required.
"""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]
IMAGES = ROOT / 'images'
WORK = ROOT / '.build/rust-guest-image'
CACHE = WORK / 'alpine'
ALPINE = 'https://dl-cdn.alpinelinux.org/alpine/v3.23'
TARGET = 'x86_64-unknown-linux-musl'
LICENSES = 'usr/local/share/licenses/bay'


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def locked(lock):
    for line in (IMAGES / lock).read_text().splitlines():
        sha, name = line.split()
        yield name, sha


def verify(path, sha):
    if digest(path) != sha:
        raise SystemExit(f'SHA-256 mismatch: {path}')
    return path


def alpine(lock, section, fetch, env):
    for name, sha in locked(lock):
        path = CACHE / name
        if fetch and not path.exists():
            with tempfile.TemporaryDirectory(dir=CACHE) as tmp:
                download = Path(tmp) / name
                subprocess.run(['curl', '-qfsSL', '--proto', '=https', '--proto-redir', '=https',
                                '-o', download, f'{ALPINE}/{section}/x86_64/{name}'],
                               env=env, check=True)
                verify(download, sha).replace(path)
        else:
            verify(path, sha)
        yield path


def guest(env):
    channel = tomllib.loads((ROOT / 'rust-toolchain.toml').read_text())['toolchain']['channel']
    if subprocess.check_output(['rustc', '-V'], cwd=ROOT, env=env, text=True).split()[1] != channel:
        raise SystemExit(f'Expected Rust {channel}')
    subprocess.run(['cargo', 'build', '--frozen', '--release', '--target', TARGET, '-p', 'bay-guest'],
                   cwd=ROOT, env=env, check=True)
    binary = WORK / 'target' / TARGET / 'release/bay-guest'
    version = tomllib.loads((ROOT / 'Cargo.toml').read_text())['workspace']['package']['version']
    actual = subprocess.check_output([binary, 'version'], env=env, text=True)
    if actual != f'bay-guest {version} protocol=1\n':
        raise SystemExit(f'Unexpected guest version: {actual!r}')
    return binary, version


def add(layer, name, data, mode=0o644):
    member = tarfile.TarInfo(name)
    member.mode = mode
    if isinstance(data, Path):
        member.size = data.stat().st_size
        with data.open('rb') as stream:
            layer.addfile(member, stream)
    else:
        member.size = len(data)
        layer.addfile(member, io.BytesIO(data))


def directory(layer, name, uid=0, mode=0o755):
    member = tarfile.TarInfo(name)
    member.type = tarfile.DIRTYPE
    member.uid = member.gid = uid
    member.mode = mode
    layer.addfile(member)


def copy_member(layer, source, member):
    if not (member.isfile() or member.isdir() or member.issym()):
        raise SystemExit(f'Unexpected payload type: {member.name}')
    member.mtime = 0
    member.pax_headers = {}
    layer.addfile(member, source.extractfile(member) if member.isfile() else None)


def harness_inputs(agent, fetch, env):
    if not agent:
        return []
    cache = WORK / 'harness'
    cache.mkdir(exist_ok=True)
    paths = []
    for url, pin in locked('rust-harness.sha256'):
        name = url.rsplit('/', 1)[1]
        if name.startswith('omp-') != (agent == 'omp'):
            continue
        path = cache / name
        if fetch and not path.exists():
            with tempfile.TemporaryDirectory(dir=cache) as tmp:
                download = Path(tmp) / name
                subprocess.run(['curl', '-qfsSL', '--proto', '=https', '--proto-redir', '=https',
                                '-o', download, url], env=env, check=True)
                verify(download, pin).replace(path)
        paths.append(verify(path, pin))
    return paths


def pi_runtime(layer, packages):
    # Pi's upstream binary needs the GNU loader. Keep its libraries separate
    # from Alpine's musl tools. Read data only; no package installer or scripts.
    directory(layer, 'lib64')
    directory(layer, 'opt/pi-lib')
    for package in packages:
        data = subprocess.check_output(['ar', 'p', package, 'data.tar.xz'])
        with tarfile.open(fileobj=io.BytesIO(data), mode='r:xz') as deb:
            for member in deb:
                name = member.name.removeprefix('./')
                if name.startswith('usr/share/doc/') and name.endswith('/copyright'):
                    member.name = f'{LICENSES}/{package.name}.copyright'
                elif name.startswith('usr/lib/x86_64-linux-gnu/') and member.isfile():
                    leaf = name.rsplit('/', 1)[1]
                    if leaf == 'ld-linux-x86-64.so.2':
                        member.name = 'lib64/' + leaf
                    elif leaf.startswith('libstdc++.so.6.'):
                        member.name = 'opt/pi-lib/libstdc++.so.6'
                    elif leaf in ('libc.so.6', 'libm.so.6', 'libdl.so.2', 'libpthread.so.0',
                                  'libgcc_s.so.1', 'librt.so.1', 'libresolv.so.2'):
                        member.name = 'opt/pi-lib/' + leaf
                    else:
                        continue
                else:
                    continue
                copy_member(layer, deb, member)


def harness_layer(path, agent, inputs):
    with tarfile.open(path, 'w') as layer:
        for name, pin in locked('licenses/SHA256SUMS'):
            if name.startswith(agent + '-'):
                add(layer, f'{LICENSES}/{name}', verify(IMAGES / 'licenses' / name, pin))
        if agent == 'omp':
            add(layer, 'usr/local/bin/omp', inputs[0], 0o755)
            return
        directory(layer, 'opt')
        pi_runtime(layer, inputs[1:])
        with tarfile.open(inputs[0], 'r:gz') as archive:
            for member in archive:
                if not (member.name == 'pi' or member.name.startswith('pi/')) or '..' in member.name.split('/'):
                    raise SystemExit('Unexpected Pi path')
                member.name = 'opt/' + member.name
                member.uid = member.gid = 0
                member.uname = member.gname = ''
                copy_member(layer, archive, member)
        directory(layer, 'usr/local/share/bay')
        add(layer, 'usr/local/share/bay/pi-session.mjs', IMAGES / 'pi-session.mjs')
        add(layer, 'usr/local/bin/pi',
            b'#!/bin/sh\nexport LD_LIBRARY_PATH=/opt/pi-lib\nexec /opt/pi/pi "$@"\n', 0o755)


def tools_layer(path, packages, binary):
    # APK v2 concatenates signature, control and data tar streams. Never
    # unpack a path or follow a package symlink on the build host.
    payload = set()
    directories = set()
    with tarfile.open(path, 'w') as layer:
        # Implicit directories can inherit the importer's private umask and
        # leave root-owned Git helpers and terminfo unreadable by uid 1000.
        for name in ['usr/local/share/licenses', LICENSES, f'{LICENSES}/apks']:
            directory(layer, name)
        for package in packages:
            with tarfile.open(package, 'r:gz', ignore_zeros=True) as apk:
                info = apk.extractfile('.PKGINFO').read()
                add(layer, f'{LICENSES}/apks/{package.name}.txt', info)
                for member in apk:
                    if member.name.startswith('.'):
                        continue
                    if member.isdir():
                        if member.name in directories:
                            continue
                        directories.add(member.name)
                    else:
                        payload.add(member.name)
                    copy_member(layer, apk, member)
        for name, sha in locked('licenses/SHA256SUMS'):
            if name.startswith(('git-', 'tmux-')):
                add(layer, f'{LICENSES}/{name}', verify(IMAGES / 'licenses' / name, sha))
        add(layer, 'usr/local/bin/bay-guest', binary, 0o755)
    return payload


def base_layer(path, rootfs, replaced):
    account = {'etc/passwd': b'dev:x:1000:1000:Bay:/home/dev:/bin/sh\n',
               'etc/group': b'dev:x:1000:\n', 'etc/shadow': b'dev:!::0:::::\n'}
    with tarfile.open(rootfs, 'r:gz') as base, tarfile.open(path, 'w') as layer:
        for member in base:
            name = member.name.removeprefix('./')
            # In particular, xxd replaces a BusyBox symlink with a regular file.
            if name == '.' or name in replaced:
                continue
            member.name = name
            if name in account:
                data = base.extractfile(member).read() + account.pop(name)
                member.size = len(data)
                member.mtime = 0
                layer.addfile(member, io.BytesIO(data))
            else:
                copy_member(layer, base, member)
        if account:
            raise SystemExit('Missing Alpine account files')
        # Guest::prepare creates /home/dev on the writable layer. Copying up
        # a lower-layer home introduces overlay xattrs into portable data.
        directory(layer, 'work', uid=1000, mode=0o700)


def image(tmp, rootfs, packages, binary, version, agent, inputs):
    layers = ['base.tar', 'tools.tar']
    replaced = tools_layer(tmp / 'tools.tar', packages, binary)
    base_layer(tmp / 'base.tar', rootfs, replaced)
    if agent:
        harness_layer(tmp / 'agent.tar', agent, inputs)
        layers.append('agent.tar')
    config = {
        'architecture': 'amd64', 'os': 'linux',
        'config': {
            'Env': ['PATH=/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin',
                    'HOME=/home/dev', 'TERM=xterm-256color'],
            'Cmd': ['/bin/sh'],
            'Labels': {'io.bay.guest.version': version, 'io.bay.guest.protocol': '1'},
        },
        'rootfs': {'type': 'layers', 'diff_ids': ['sha256:' + digest(tmp / p) for p in layers]},
    }
    if agent:
        config['config']['Labels']['io.bay.guest.agent'] = agent
    manifest = [{'Config': 'config.json', 'RepoTags': ['bay-guest:local'], 'Layers': layers}]
    with tarfile.open(tmp / 'shell.tar', 'w') as archive:
        add(archive, 'manifest.json', json.dumps(manifest, separators=(',', ':')).encode())
        add(archive, 'config.json', json.dumps(config, separators=(',', ':')).encode())
        for name in layers:
            add(archive, name, tmp / name)
    output = WORK / f'{agent or "shell"}.tar'
    (tmp / 'shell.tar').replace(output)
    print(f'{digest(output)}  {output}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--fetch', action='store_true', help='download locked inputs only')
    parser.add_argument('--agent', choices=['omp', 'pi'], help='build a separate native harness image')
    args = parser.parse_args()
    fetch = args.fetch
    os.umask(0o077)
    CACHE.mkdir(parents=True, exist_ok=True)
    (WORK / 'home').mkdir(exist_ok=True)
    env = {
        'HOME': str(WORK / 'home'), 'PATH': os.environ['PATH'],
        'CARGO_HOME': str(WORK / 'cargo'), 'CARGO_TARGET_DIR': str(WORK / 'target'),
        'CARGO_ENCODED_RUSTFLAGS': '\x1f'.join([f'--remap-path-prefix={ROOT}=/bay',
                                               '-Cstrip=symbols', '-Clink-arg=-Wl,--build-id=none']),
        'RUSTUP_AUTO_INSTALL': '0',
    }
    if 'RUSTUP_HOME' in os.environ:
        env['RUSTUP_HOME'] = os.environ['RUSTUP_HOME']
    rootfs, = alpine('rust-base.sha256', 'releases', fetch, env)
    inputs = harness_inputs(args.agent, fetch, env)
    packages = [p for lock in ('apks.sha256', 'git-apks.sha256', 'cxx-apks.sha256')
                for p in alpine(lock, 'main', fetch, env)]
    if fetch:
        subprocess.run(['cargo', 'fetch', '--locked', '--target', TARGET],
                       env=env, cwd=ROOT, check=True)
        return
    with tempfile.TemporaryDirectory(dir=WORK) as tmp:
        image(Path(tmp), rootfs, packages, *guest(env), args.agent, inputs)


if __name__ == '__main__':
    main()
