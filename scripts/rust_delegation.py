"""Model-selected bash delegation in a disposable Git project, never on the host."""
import hashlib
import json
from pathlib import Path
import shlex
import shutil
import uuid

from lab import FIX, digest, eventually, require
from rust_continuation import complete
from rust_routes import inventory


FILES = {
    'src/clamp.h': 'int clamp(int n, int lo, int hi);\n',
    'src/fallback.c': '#include "clamp.h"\nint clamp(int n, int lo, int hi) { (void)lo; (void)hi; return n; }\n',
    'tests/check.c': '''#include "clamp.h"
#include <limits.h>
#include <stdio.h>
int main(void) {
    const int values[] = {INT_MIN, -900, -1, 0, 1, 42, 1000, INT_MAX};
    int count = 0;
    for (int low = 0; low < 8; low++) for (int high = low; high < 8; high++) {
        for (int i = 0; i < 8; i++) {
            int n = values[i], lo = values[low], hi = values[high];
            int expected = n < lo ? lo : n > hi ? hi : n;
            if (clamp(n, lo, hi) != expected) { puts("incorrect"); return 1; }
            count++;
        }
    }
    printf("passed %d\\n", count);
}
''',
    'Makefile': 'SRC = $(or $(wildcard src/clamp.c),src/fallback.c)\ncheck:\n'
                '\tcc -std=c11 -Wall -Wextra -Werror -Isrc -include clamp.h $(SRC) tests/check.c -o /tmp/check\n\t/tmp/check\n',
    '.gitignore': 'build/\n',
}
PROFILE = {
    '.vimrc': 'set number\nset expandtab shiftwidth=4\n',
    '.omp/agent/config.yml': 'startup: {setupWizard: false, changelogMode: hidden}\n'
        'modelRoles: {default: inference/qwen, smol: inference/qwen, slow: inference/qwen}\n',
    '.omp/agent/parent.md': 'Use the bash tool to run the requested command exactly once. After it succeeds reply done.',
    '.omp/agent/worker.md': 'You are a C programmer. Call write once to implement the requested source file.',
}


def recover(lab, run, ws, ident, source):
    archive, key = lab.root / 'range.bay', lab.root / 'recovery.key'
    run('checkpoint', '--id', ident, '--label', 'tested')
    expected = inventory(ws, ('project', 'home/.omp/agent/sessions', 'home/.vimrc', 'history'))
    run('keygen', key)
    run('export', '--id', ident, '--key', key, '--out', archive)
    run('emergency-stop', '--all')
    shutil.rmtree(source)
    shutil.rmtree(lab.stores['coding'])
    lab.stores['replay'] = lab.root / 'replay'

    def replay(*args):
        return lab.bay(*args, dest='replay').stdout.strip()

    replay('init')
    request = ['fork', 'offline', '--key', key, archive]
    plan = json.loads(replay(*request, '-n'))['plan_id']
    restored = replay(*request, '--confirm', plan)
    target = lab.stores['replay'] / 'workspaces' / restored
    actual = inventory(target, ('project', 'home/.omp/agent/sessions', 'home/.vimrc'))
    actual.update(inventory(target / 'ancestry' / ident, ('history',)))
    require(expected == actual, 'recovered project, index, permissions, profile, sessions or history differ')
    status = json.loads(replay('plan', restored))
    require(status['network'] == 'off' and status['entry_kind'] == 'shell', 'fork inherited startup or network')
    require(replay('exec', restored, '--', 'make', 'check').endswith('passed 288'), 'offline rebuild failed')
    print('Tracked edit: original untouched, full source-free fork and offline rebuild passed')


def exercise(lab, bridge, backend, probe, generations, *, tracked=False):
    root = lab.root
    lab.stores['coding'] = root / 'coding'
    source = root / 'range'
    source.mkdir()
    sid = str(uuid.uuid4())
    guest = '/home/dev/.omp/agent/'
    args = ['omp', '--model', 'inference/qwen', '--thinking', 'off', '--no-context-files',
            '--no-skills', '--no-rules', '--no-extensions', '--auto-approve']
    task = ('Use the write tool to create src/clamp.c with only the C function int clamp(int n, int lo, int hi) '
            'returning lo if n is below lo, hi if n is above hi, otherwise n. After the tool succeeds reply done.')
    worker = [*args, '--tools', 'write', '--system-prompt-template', guest + 'worker.md',
              '--session-id', sid, '-p', task]
    check = ['python3', '-IB', 'probe.py', *lab.canary_paths, str(bridge.server_port), 'inference']
    files = dict(FILES, **{'probe.py': probe, 'delegate.sh': 'set -eu\n' + shlex.join(check) + '\nexec ' + shlex.join(worker) + '\n'})
    if tracked:
        files = dict(FILES)
        del files['src/fallback.c']
        files['src/clamp.c'] = ('#include "clamp.h"\nint clamp(int n, int lo, int hi) {\n'
                                '    if (n < lo) return lo;\n    if (n > hi) return lo;\n    return n;\n}\n')
    for name, data in files.items():
        path = source / name
        path.parent.mkdir(exist_ok=True)
        path.write_text(data)
        if tracked:
            path.chmod(0o644)
            if path.parent != source:
                path.parent.chmod(0o755)
    lab.cmd(['/bin/sh', '-ec', 'git init -q -b main --template=; git add .; '
             'git -c user.name=Lab -c user.email=lab@example.invalid commit -qm initial'], cwd=source)
    if tracked:
        (source / 'note').write_text('staged')
        lab.cmd(['git', 'add', 'note'], cwd=source)
        (source / 'note').write_text('unstaged')
        (source / 'build').mkdir()
        (source / 'build/local').write_bytes(b'ignored\x00bytes')
    expected = inventory(source, ('.',))

    def run(*args):
        return lab.bay(*args, dest='coding').stdout.strip()

    run('init')
    # Provider slots are not profile files, including this synthetic lab slot.
    require(backend['apiKey'] == 'synthetic-only', 'personal provider prohibited')
    rejected = root / 'provider.json'
    rejected.write_text(json.dumps(dict(providers=dict(inference=backend))))
    result = lab.bay('profile', 'diff-file', '--channel', 'unsafe', '--mode', 'seed',
                     '--to', '.omp/agent/models.yml', rejected, dest='coding', expect=False)
    require(result.returncode and 'contents withheld' in result.stderr
            and 'synthetic-only' not in result.stdout + result.stderr, 'provider profile not safely refused')
    profile = PROFILE
    enrollment = []
    for index, (name, text) in enumerate(profile.items()):
        path = root / f'profile-{index}'
        path.write_text(text)
        channel = f'coding-{index}'
        diff = run('profile', 'diff-file', '--channel', channel, '--mode', 'seed', '--to', name, path)
        run('profile', 'publish', '--channel', channel, '--approve-scope', diff.split()[-1])
        enrollment.extend(['--profile', channel])
    parent = [*args, '--tools', 'bash', '--system-prompt-template', guest + 'parent.md']
    ident = run('enroll', 'range', '--from', source, '--quiesced', '--network', 'balanced',
                '--omp-binary', lab.image, '--entry', 'omp', *enrollment, '--yes', '--', *parent)
    ws = lab.stores['coding'] / 'workspaces' / ident
    require(all((ws / 'home' / name).read_text() == text for name, text in profile.items()), 'profile mismatch')
    (ws / 'home/.omp/agent/models.yml').write_text(json.dumps(dict(providers=dict(inference=backend))))
    failed = lab.bay('exec', ident, '--', 'make', 'check', dest='coding', expect=False)
    require(failed.returncode and 'incorrect' in failed.stdout + failed.stderr, 'baseline not red: ' + failed.stderr[-400:])
    before = inventory(ws / 'project', ('.',))
    run('policy', 'grant-model', 'inference', '--id', ident, '--model', 'qwen', '--ttl', '5m',
        '--url', f'http://127.0.0.1:{bridge.server_port}/v1/chat/completions')
    pane = lab.pane('delegate', attach=False)
    command = ['env', 'BAY_HOME=' + str(lab.stores['coding']), str(lab.bin)]
    lab.cmd([*lab.herd, 'pane', 'run', pane, 'cd ' + shlex.quote(str(source)) + ' && ' + shlex.join(command)])
    lab.screen(pane, 'manager', 'Qwen', 25)
    journals = ws / 'home/.omp/agent/sessions'
    log = lab.evidence / 'model.log'
    mark = log.stat().st_size
    prompt = ('Delegate the fix to the coding agent. Call bash once with command `sh delegate.sh` '
              'and timeout 150 seconds. Wait for the result, then answer done.')
    if tracked:
        prompt = ('Use bash to edit src/clamp.c with sed -i. On line 4 only, replace lo with hi. '
                  'Use the line number as the sed address. Keep everything else unchanged. Reply done.')
    lab.send(pane, prompt)
    def finished():
        paths = list(journals.rglob('*.jsonl'))
        return ((tracked or any(sid in p.name and complete(p, 0) for p in paths))
                and any(sid not in p.name and complete(p, 0) for p in paths))
    try:
        eventually(finished, 195, 'parent and child assistant completion')
    except Exception:
        if not lab.guard_error:
            for path in journals.rglob('*.jsonl'):
                messages = [json.loads(row).get('message', {}) for row in path.read_bytes().splitlines() if row.endswith(b'}')]
                print('child' if sid in path.name else 'parent',
                      [(m.get('role'), m.get('stopReason'), m.get('isError')) for m in messages if m][-12:])
            print(lab.cmd([*lab.herd, 'pane', 'read', pane, '--source', 'visible', '--format', 'text']).stdout[-900:])
        raise
    run('stop', ident)
    run('policy', 'revoke', 'inference', '--id', ident)
    selected = json.loads(run('entry', 'status', '--id', ident))['omp']
    require(selected and selected != sid, 'worker became primary')

    def tool(session, name):
        path, = journals.rglob(f'*{session}*.jsonl')
        turns = [json.loads(row).get('message', {}) for row in path.read_bytes().splitlines()]
        calls = [part for m in turns if m.get('role') == 'assistant' for part in m['content']
                 if part['type'] == 'toolCall']
        require(calls and (name == 'write' or len(calls) == 1), f'{len(calls)} calls for {name}')
        for call in calls:
            require(call['name'] == name, 'unexpected tool')
            result, = [m for m in turns if m.get('role') == 'toolResult' and m['toolCallId'] == call['id']]
            require(not result.get('isError'), 'failed ' + name + ': ' + str(result['content'])[-350:])
            if name == 'write':
                require(call['arguments']['path'] in ('src/clamp.c', '/work/repo/src/clamp.c'),
                        'out-of-scope worker edit')
        print(name, 'verified tool receipts:', len(calls))
        return calls[-1]['arguments'], result

    invocation, receipt = tool(selected, 'bash')
    changed = 'src/clamp.c'
    after = inventory(ws / 'project', ('.',))
    if tracked:
        require('sed' in invocation['command'] and changed in invocation['command'], 'unexpected edit command')
        require(before.pop(changed)[0] == after.pop(changed)[0] == 0o100644, 'changed source mode')
        fixed = files[changed].replace('if (n > hi) return lo;', 'if (n > hi) return hi;')
        require((ws / 'project' / changed).read_text() == fixed, 'unexpected tracked edit: ' + invocation['command'][:200])
    else:
        require(invocation.get('command') == 'sh delegate.sh' and 'nested-confined' in str(receipt['content']),
                'delegation was not executed by the model tool call')
        write, _ = tool(sid, 'write')
        require(changed not in before and after.pop(changed, None), 'missing new file')
        require(write['content'].strip() == (ws / 'project' / changed).read_text().strip(), 'worker output mismatch')
    require(before == after and inventory(source, ('.',)) == expected, 'collateral damage or host write')
    require(generations(log, mark) >= (2 if tracked else 4) and not bridge.unapproved,
            'missing generation or unauthorized upstream')
    require(run('exec', ident, '--', 'make', 'check').endswith('passed 288'), 'held-out build failed')
    manifest = dict(files=files if tracked else FILES, profile=profile, prompt=prompt, parent=parent, backend=backend)
    if tracked:
        recover(lab, run, ws, ident, source)
    else:
        manifest.update(probe=probe, task=task)
        print('Delegation: model bash -> OMP write; original unchanged; revoked before C rebuild and 288 assertions')
    print('Fixture SHA256:', hashlib.sha256(json.dumps(manifest, sort_keys=True).encode()).hexdigest())
    for tool_path in [lab.bin, lab.image, lab.herd[0], FIX/'llama/llama-server', lab.qwen3,
                      '/usr/bin/cc', '/usr/bin/make', '/usr/bin/git', '/usr/bin/bwrap']:
        print(Path(tool_path).name, digest(Path(tool_path)))
