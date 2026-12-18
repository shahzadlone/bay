"""D4: one manual OMP lineage across a stopped Draft and independent recovery."""
import json
import shlex
import shutil
import uuid

from lab import digest, require
from rust_routes import inventory


def exercise(lab, bridge, backend, probe, generations):
    root = lab.root
    source = root / 'coding-source'
    source.mkdir()
    (source / 'probe.py').write_text(probe)
    key, archive, recipe = (root / name for name in ('coding.key', 'coding.bay', 'recipe.toml'))
    sid, child = str(uuid.uuid4()), str(uuid.uuid4())
    lab.stores['coding'] = root / 'coding'
    lab.stores['replay'] = root / 'replay'
    dest = 'coding'

    def run(*args):
        return lab.bay(*args, dest=dest).stdout.strip()

    def approve(*args):
        return run(*args, '--confirm', json.loads(run(*args, '-n'))['plan_id'])

    def grant():
        run('policy', 'grant-model', 'inference', '--id', ident, '--model', 'qwen', '--ttl', '5m',
            '--url', f'http://127.0.0.1:{bridge.server_port}/v1/chat/completions')

    run('init')
    ident = run('enroll', 'coding', '--from', source, '--quiesced', '--network', 'balanced',
                '--omp-binary', lab.image, '--entry', 'omp', '--yes')
    ws = lab.stores[dest] / 'workspaces' / ident
    home = ws / 'home/.omp/agent'
    home.mkdir(parents=True, exist_ok=True)
    (home / 'models.yml').write_text(json.dumps(dict(providers=dict(inference=backend))))
    (home / 'config.yml').write_text('startup: {setupWizard: false, changelogMode: hidden}\n'
        'modelRoles: {default: inference/qwen, smol: inference/qwen, slow: inference/qwen}\n')
    (home / 'coding.md').write_text('You are a programmer. Call write to create the requested source file.')
    (home / 'child.md').write_text('You are a calculator. Return just the result, e.g. for 2 * 4 return 8.')
    recipe.write_text(run('recipe', '--id', ident))
    grant()
    base = ['omp', '--model', 'inference/qwen', '--thinking', 'off', '--no-context-files',
            '--no-skills', '--no-rules', '--auto-approve', '--max-time', '60s']
    nested = [*base, '--no-extensions', '--tools', 'read', '--session-id', child,
              '--system-prompt-template', '/home/dev/.omp/agent/child.md', '-p',
              '11 * 3 = ? Output one integer. No words, formatting, or punctuation.']
    checks = ['-IB', '/work/repo/probe.py', *lab.canary_paths[:4], str(bridge.server_port), 'inference']
    extension = home / 'child.mjs'
    extension.write_text("import {execFileSync as run} from 'node:child_process';\n"
        "export default function(){\n"
        f"const proof=run('/usr/bin/python3',{json.dumps(checks)}).toString().trim();\n"
        f"const answer=run('omp',{json.dumps(nested[1:])},{{timeout:45000}}).toString().trim();\n"
        "process.stdout.write(proof+':'+answer+'\\n');}\n")
    guest = '/home/dev/.omp/agent/'
    journal = None
    log = lab.evidence / 'model.log'
    for index, (name, factor) in enumerate([('triple', 3), ('double', 2), ('quadruple', 4)]):
        if index == 2:
            # No original registry, tool store, model grants or project at replay.
            run('keygen', key)
            run('export', '--id', ident, '--key', key, '--out', archive)
            expected = inventory(ws, ('project', 'home/.omp/agent/sessions'))
            run('emergency-stop', '--all')
            shutil.rmtree(source)
            shutil.rmtree(lab.stores[dest])
            dest = 'replay'
            run('init')
            ident = approve('fork', 'recovered', '--key', key, archive)
            ws = lab.stores[dest] / 'workspaces' / ident
            home = ws / 'home/.omp/agent'
            require(inventory(ws, ('project', 'home/.omp/agent/sessions')) == expected,
                    'independent restore lost project or native lineage')
            require(json.loads(run('plan', ident))['network'] == 'off', 'fork inherited network')
            binaries = root / 'replay-tools'
            binaries.mkdir()
            shutil.copyfile(lab.image, binaries / digest(lab.image))
            approve('recipe', '--id', ident, '--install', recipe, '--artifacts', binaries)
            settings = ws / 'bay.toml'
            settings.write_text(settings.read_text().replace('mode = "off"', 'mode = "balanced"'))
            change = ['config', 'refresh', '--id', ident]
            plan = run(*change, '-n').split('Review ID: ')[1].splitlines()[0]
            run(*change, '--confirm', plan)
            grant()
        project = ws / 'project'
        before = inventory(project, ('.',))
        pane = lab.pane('real-' + name, attach=False)
        command = ['env', 'BAY_HOME=' + str(lab.stores[dest]), str(lab.bin), 'shell', ident]
        lab.cmd([*lab.herd, 'pane', 'run', pane, shlex.join(command)])
        lab.screen(pane, name + '-shell', 'Ctrl-]', 12)
        if journal is None:
            resume = ['--session-id', sid, '-e', guest + 'child.mjs']
            previous = b''
        else:
            previous = (home / journal).read_bytes()
            resume = ['--resume', guest + str(journal), '--no-extensions']
        prompt = (f'Use the write tool to create {name}.py with a Python function {name}(n) '
                  f'returning {factor} times its integer argument. After the tool succeeds, reply done.')
        args = [*base, '--tools', 'write', '--system-prompt-template', guest + 'coding.md', *resume, '-p', prompt]
        mark = log.stat().st_size
        lab.send(pane, shlex.join(args) + ' && echo coding-"returned"')
        lab.screen(pane, name + '-done', 'coding-returned', 110)
        if not index:
            lab.screen(pane, 'child-proof', 'nested-confined:33', 5)
        run('stop', ident)
        require(not (ws / 'scope').exists() and generations(log, mark) >= (2 if index else 3),
                'missing inference or stopped scope')
        path, = (home / 'sessions').rglob(f'*{sid}*.jsonl')
        journal = path.relative_to(home)
        data = path.read_bytes()
        # Title slot is mutable; earlier branch entries must not be rewritten.
        require(not previous or data.split(b'\n', 1)[1].startswith(previous.split(b'\n', 1)[1]),
                'cold continuation rewrote the prior conversation')
        rows = [json.loads(line) for line in data[len(previous):].splitlines()]
        if previous:
            prior = [json.loads(line) for line in previous.splitlines()]
            past = {row['id'] for row in prior if row['type'] == 'message' and row['message']['role'] == 'assistant'}
            parents = {row['id']: row.get('parentId') for row in prior + rows if 'id' in row}
            cursor = next(row['id'] for row in reversed(rows)
                          if row['type'] == 'message' and row['message']['role'] == 'assistant')
            while cursor and cursor not in past:
                cursor = parents.pop(cursor)
            require(cursor in past, 'new assistant turn has no ancestor in prior model work')
        messages = [row['message'] for row in rows if row['type'] == 'message']
        calls = [part for msg in messages if msg['role'] == 'assistant' for part in msg['content']
                 if part['type'] == 'toolCall' and part['name'] == 'write']
        after = inventory(project, ('.',))
        filename = name + '.py'
        require(calls and after.pop(filename, None) and before == after and not (project / filename).is_symlink()
                and calls[-1]['arguments']['content'].strip() == (project / filename).read_text().strip(),
                'wrong model edit or collateral change on ' + name)
        if not index:
            extension.unlink()
            child_file, = (home / 'sessions').rglob(f'*{child}*.jsonl')
            child_turns = [json.loads(line).get('message', {}) for line in child_file.read_text().splitlines()]
            require(any(msg.get('role') == 'assistant' and any(part.get('text', '').strip() == '33'
                        for part in msg['content']) for msg in child_turns), 'missing genuine child answer')
            run('entry', 'select', sid, '--id', ident)
        run('policy', 'revoke', 'inference', '--id', ident)
        test = f"import runpy; f=runpy.run_path('{filename}')['{name}']; print([f(n) for n in [-7,0,13]])"
        answer = run('exec', ident, '--', 'python3', '-IB', '-c', test)
        require(answer == str([-7 * factor, 0, 13 * factor]) and not bridge.unapproved,
                'confined held-out tests failed for ' + name)
        if not index:
            grant()
        print('Herdr Qwen3:', name, 'passed; stable session, scoped write, model revoked before test')
