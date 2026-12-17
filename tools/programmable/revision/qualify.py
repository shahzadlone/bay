#!/usr/bin/env -S python3 -I
"""Exercise local supervisor boundaries with binary files and competing writers."""
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import uuid


def sha(data):
    return hashlib.sha256(data).hexdigest()


def run(root, binary):
    store = root / 'private'
    workspace = str(uuid.uuid4())
    cmd = [binary, '--store', store]

    def call(*args, reject=False):
        proc = subprocess.run([*cmd, *args], cwd=root, env={'PATH': '/usr/bin:/bin'}, capture_output=True, timeout=10)
        if reject:
            assert proc.returncode == 1 and not proc.stdout, proc
            return
        if proc.returncode:
            raise RuntimeError(proc.stderr)
        return json.loads(proc.stdout)

    call('init', workspace)
    name = b'bin/\xff'
    envelope = root / 'source'

    def submit(value, base=None, resolves=None, reject=False):
        entry = dict(path=name.hex(), mode=493, data=value.hex(), sha256=sha(value))
        doc = dict(profile='bay.source.1-preview', workspace=workspace, proposal=str(uuid.uuid4()),
                   base=base, author='local', issuer='synthetic', revision=sha(value), kind='files',
                   dependencies={}, files=[entry], deleted=[])
        if resolves is not None:
            doc['resolves'] = resolves
        data = json.dumps(doc, separators=(',', ':')).encode()
        envelope.write_bytes(data)
        call('submit', envelope, '0' * 64, reject=True)
        if reject:
            call('submit', envelope, sha(data), reject=True)
            call('inspect', sha(data), reject=True)
            return
        candidate = call('submit', envelope, sha(data))['candidate']
        assert candidate == sha(data) and call('inspect', candidate) == doc
        for change in [dict(author='changed'), dict(permissions=['install']),
                       dict(files=[dict(entry, path=b'../file'.hex())]), dict(files=[entry, entry])]:
            bad = json.dumps(dict(doc, **change), separators=(',', ':')).encode()
            envelope.write_bytes(bad)
            call('submit', envelope, sha(bad), reject=True)
            call('inspect', sha(bad), reject=True)
        return candidate

    def review(candidate):
        return review_with(candidate, sha(b'artifact'), sha(b'inputs'))

    def review_with(candidate, artifact, inputs):
        attest = ['attest', candidate, artifact, inputs, str(uuid.uuid4())]
        bad = call(*attest)['evidence']
        operation = str(uuid.uuid4())
        expires = str(int(time.time()) + 300)
        call('release', bad, operation, expires, reject=True)
        evidence = call(*attest, '--passed')['evidence']
        args = ['release', evidence, operation, expires]
        call('release', evidence, operation, '1', reject=True)
        plan = call(*args)['plan_id']
        return [*args, '--confirm', plan]

    first = submit(b'\x00\xff')
    action = review(first)
    assert not call(*action)['replay']
    assert call(*action)['replay'] and call('receipt', action[2])['candidate'] == first
    call(*action[:3], str(int(action[3]) + 1), *action[4:], reject=True)
    proposals = [submit(b'a', first), submit(b'b', first)]
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        plans = list(map(review, proposals))
        results = list(pool.map(lambda argv: subprocess.run([*cmd, *argv], capture_output=True, timeout=10), plans))
    assert sorted(p.returncode for p in results) == [0, 1]
    assert all(call('inspect', candidate)['base'] == first for candidate in proposals)
    winner = next(i for i, p in enumerate(results) if not p.returncode)
    left, right = proposals[winner], proposals[1 - winner]
    submit(b'combined', left, first, reject=True)
    submit(b'combined', left, left, reject=True)
    submit(b'combined', None, right, reject=True)
    def payload(candidate):
        return bytes.fromhex(call('inspect', candidate)['files'][0]['data'])

    # Test the actual result, not a claimed pass from either branch. This
    # fixture requires preserving both edits in current-head-first order.
    expected = payload(left) + payload(right)
    inputs = sha(b'concatenate-v1:' + left.encode() + right.encode())
    broken = submit(expected[::-1], left, right)
    assert payload(broken) != expected
    failed = call('attest', broken, sha(payload(broken)), inputs, str(uuid.uuid4()))['evidence']
    call('release', failed, str(uuid.uuid4()), str(int(time.time()) + 300), reject=True)
    combined = submit(expected, left, right)
    assert payload(combined) == expected
    action = review_with(combined, sha(expected), inputs)
    preview = call(*action[:4])
    assert preview['release']['previous'] == left and preview['resolves'] == right
    # A disconnected recipient receives the resolution first, then its parents.
    peer = root / 'peer'
    cmd[-1] = peer
    call('init', workspace)
    call('submit', store / combined, combined, reject=True)
    for candidate in (first, left, right, right, combined):
        assert call('submit', store / candidate, candidate)['candidate'] == candidate
    call(*action, reject=True)
    assert call('inspect', combined)['resolves'] == right
    call('receipt', action[2], reject=True)
    for revision in (first, left):
        assert call(*review(revision))['receipt']['candidate'] == revision
    assert payload(combined) == payload(left) + payload(right)
    # Hold source, verifier, operation, expiry and generation constant: only
    # the recipient journal's authority differs.
    evidence = call('attest', combined, sha(payload(combined)), inputs,
                    preview['verification']['verifier'], '--passed')['evidence']
    assert evidence == action[1]
    local = [*action[:-1], call(*action[:4])['plan_id']]
    assert local[-1] != action[-1]
    call(*action, reject=True)
    call('receipt', action[2], reject=True)
    recipient = call(*local)['receipt']
    assert recipient['candidate'] == combined and recipient['policy'] != preview['release']['policy']
    cmd[-1] = store
    call('receipt', local[2], reject=True)
    missing = root / 'withheld'
    (store / right).rename(missing)
    call(*action, reject=True)
    call('receipt', action[2], reject=True)
    missing.rename(store / right)
    assert call(*action)['receipt']['candidate'] == combined
    assert call(*action)['replay']
    assert all(call('inspect', candidate)['base'] == first for candidate in proposals)
    print('Disconnected import, sibling resolution, missing parent and independent release passed')
    dest = root / 'git'
    export = ['export', first, dest]
    approval = call(*export)['plan_id']
    assert not dest.exists()
    call('export', first, root / 'other', '--confirm', approval, reject=True)
    receipt = call(*export, '--confirm', approval)
    call(*export, '--confirm', approval, reject=True)
    env = dict(PATH='/usr/bin:/bin', GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL='/dev/null')
    assert subprocess.check_output(['git', 'write-tree'], env=env, cwd=dest).decode().strip() == receipt['tree']
    assert subprocess.check_output(['git', 'show', b':' + name], env=env, cwd=dest) == b'\x00\xff'
    assert os.stat(os.fsencode(dest) + b'/' + name).st_mode & 0o777 == 0o755
    (store / first).write_bytes(b'corrupt')
    call('inspect', first, reject=True)
    print('Competing writers, receipt replay, no-clobber export, raw Git path and tampering passed')


if __name__ == '__main__':
    if not __debug__ or os.getuid() == 0:
        raise SystemExit('run unprivileged without -O')
    with tempfile.TemporaryDirectory() as base:
        run(Path(base), Path(sys.argv[1]).resolve(strict=True))
