#!/usr/bin/env -S python3 -I
"""Exercise a single pinned Bay host with disposable stopped Drafts on the chosen TMPDIR."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys


PAIRS = [('parser.rs', 'Parser.rs'), ('straße.rs', 'STRASSE.rs'), ('é.rs', 'e\u0301.rs')]
SPELLING = b'directory entry spelling'
COLLISION = b'case or Unicode filename collision'
STALE = b'stale transfer inputs'


def digest(binary):
    with binary.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def exercise(binary, root, direction, saved, folding, name, alias):
    env = dict(HOME=str(root), BAY_HOME=str(root / 'registry'), PATH='/usr/bin:/bin')

    def call(*args, reasons=()):
        result = subprocess.run([binary, *args], cwd=root, env=env, capture_output=True, timeout=15)
        assert result.returncode == int(bool(reasons)), (args, result)
        if reasons:
            assert any(reason in result.stderr for reason in reasons), (args, result.stderr)
        return result.stdout.strip()

    call('init')
    host = root / 'host'
    host.mkdir()
    original = {name: b'base', 'a': b'first', 'note': b'original'}
    for path, data in original.items():
        (host / path).write_bytes(data)
    ident = call('enroll', 'matrix', '--from', host, '--allow-exchange', '--quiesced', '--yes').decode()
    ws = root / 'registry/workspaces' / ident
    draft = ws / 'project'
    src, dst = (draft, host) if direction == 'apply' else (host, draft)
    for tree in (src, dst):
        if folding:
            for path in original:
                (tree / path).unlink()
            subprocess.run(['chattr', '+F', tree], check=True)
            for path, data in original.items():
                (tree / path).write_bytes(data)
        if folding:
            assert (tree / name).samefile(tree / alias), (name, alias, tree)
        else:
            assert not (tree / alias).exists()
    stage = root / 'stage'
    stage.mkdir(mode=0o700)
    (stage / 'base').write_bytes(b'base')
    (stage / 'result').write_bytes(b'combined')
    (src / name).write_bytes(b'incoming')
    (src / 'a').write_bytes(b'also changed')
    (src / 'note').write_bytes(b'one')
    (dst / 'note').write_bytes(b'two')
    common = ['--id', ident]
    # A source-side sibling present only in the chosen snapshot must
    # also prevent a Keep both collision.
    (src / ('out-' + name)).write_bytes(b'source neighbor')
    selected = []
    if saved:
        selected = ['--from', call('checkpoint', *common).decode()]
        (src / name).write_bytes(b'newer unpublished')
        (src / ('out-' + name)).unlink()
    forward = [direction, *common, *selected, '-n', '--json']
    resolve = ['resolve', '--direction', direction, *common, *selected, '-n', '--json']
    single = [*forward, '--path', name]
    batch = [*single, '--path', 'a']
    merge = [*resolve, '--path', name, '--choice', 'merge', '--merge-dir', stage]
    both = [*resolve, '--path', 'note', '--choice', 'both', '--save-as', alias]

    def inventory():
        def files(tree):
            return {p.name: (p.read_bytes(), p.stat().st_ino, p.stat().st_mode, p.stat().st_mtime_ns)
                    for p in tree.iterdir()}
        # The reconciliation state includes the comparison base, pending
        # pointer and all committed receipt IDs. Preview files are not receipts.
        return (files(src), files(dst), files(stage), (ws / 'history/index').read_bytes(),
                (ws / 'reconcile/state.json').read_bytes())

    def reject(args, *reasons):
        before = inventory()
        call(*args, reasons=reasons)
        assert before == inventory(), (args, 'changed inventory')

    def preview(args):
        plan = json.loads(call(*args))['plan_id']
        assert plan, args
        return plan

    def confirm(plan, command=direction):
        return [command, *common, '--confirm', plan]

    def rename(tree, old, new):
        (tree / old).rename(tree / 'moving').rename(tree / new)
        assert old not in os.listdir(tree) and new in os.listdir(tree)

    refused = (SPELLING,) if folding else (COLLISION,)
    # Keep both must not reuse an alias of a different tracked file.
    reject([*both[:-1], name], b'choose an unused sibling name')
    reject(both, *refused)
    # Unlike a live folding root, a materialized snapshot can have a
    # different filesystem. Both explicit diagnostics represent refusal.
    reject([*both[:-1], 'out-' + alias], SPELLING, COLLISION)
    unused = [*both[:-1], 'alt-' + alias]
    keep = preview(unused)
    neighbor = dst / ('alt-' + name)
    neighbor.write_bytes(b'independent')
    reject(unused, *refused)
    reject(confirm(keep), *refused)
    neighbor.unlink()
    for tree in ([dst] if saved else [src, dst]):
        one, many = preview(single), preview(batch)
        rename(tree, name, alias)
        reject(confirm(one), SPELLING if folding else STALE, *refused)
        reject(confirm(many), SPELLING if folding else STALE, *refused)
        if folding:
            reject(single, SPELLING)
            reject(batch, SPELLING)
        else:
            # On a sensitive volume a missing destination can be a conflict.
            # Even an explicit request for source must not create a twin.
            if tree == dst:
                reject([*resolve, '--path', name, '--choice', 'source'], COLLISION)
            else:
                # This is an exact destination deletion, not replacement
                # through an alias. Never infer it from a broad selection.
                before = inventory()
                review = json.loads(call(*single))
                assert review['entries'][0]['action'] == 'delete' and review['plan_id']
                assert before == inventory()
        rename(tree, alias, name)
    (dst / name).write_bytes(b'local')
    merged = preview(merge)
    rename(dst, name, alias)
    reject(merge, SPELLING if folding else b'merge requires')
    reject(confirm(merged), SPELLING if folding else b'merge requires', STALE)
    rename(dst, alias, name)
    (dst / name).write_bytes(b'base')
    # A correctly spelled batch is not collateral damage of the name policy.
    plan = preview(batch)
    call(*confirm(plan))
    assert (dst / name).read_bytes() == b'incoming' and (dst / 'a').read_bytes() == b'also changed'
    undo = ['undo', plan, *common, '-n', '--json']
    reversal = preview(undo)
    rename(dst, name, alias)
    reject(confirm(reversal, 'undo'), SPELLING if folding else b'destination changed since transfer')
    rename(dst, alias, name)
    call(*confirm(preview(undo), 'undo'))
    assert (dst / name).read_bytes() == b'base' and (dst / 'a').read_bytes() == b'first'
    # Undo restored the old destination but did not rewind the agreed
    # source bytes. Start deletion with no independent destination edit.
    (dst / name).write_bytes(b'incoming')
    (src / name).unlink()
    if saved:
        point = call('checkpoint', *common).decode()
        single = [direction, *common, '--from', point, '--path', name, '-n', '--json']
        (src / name).write_bytes(b'not in deletion checkpoint')
    deletion = preview(single)
    rename(dst, name, alias)
    reject(single, *refused)
    reject(confirm(deletion), *refused, STALE)
    assert len(json.loads(call('exchange', 'receipts', *common))) == 2
    call('checkpoint', 'verify', 'origin', *common)
    print(direction, 'saved' if saved else 'current', ascii(name), 'passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    parser.add_argument('--sha256', required=True)
    parser.add_argument('--filesystem', choices=['sensitive', 'casefold'], required=True)
    parser.add_argument('--include-cuts', action='store_true',
                        help='also run four debugger interruptions on this host and filesystem')
    args = parser.parse_args()
    if not __debug__ or os.getuid() == 0:
        parser.error('run unprivileged without -O')
    os.umask(0o077)
    binary = args.bay.resolve(strict=True)
    assert digest(binary) == args.sha256
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from rust_exchange_fixture import fixture
    for op, saved_source in [('apply', False), ('absorb', False), ('apply', True)]:
        for exact, alternate in PAIRS:
            case = dict(sha256=args.sha256, filesystem=args.filesystem, direction=op,
                        saved=saved_source, name=exact, alias=alternate)
            with fixture('bay-names-', case) as tmp:
                exercise(binary, tmp, op, saved_source, args.filesystem == 'casefold', exact, alternate)
    assert digest(binary) == args.sha256
    print(args.filesystem, args.sha256, 'nine name controls passed')
    if args.include_cuts:
        subprocess.run([sys.executable, '-IBu', Path(__file__).with_name('rust-exchange-crash.py'),
                        '--bay', binary, '--syscall', '--name-cuts', args.filesystem], check=True)
        assert digest(binary) == args.sha256
        print(args.filesystem, args.sha256, 'interrupted name controls passed')
