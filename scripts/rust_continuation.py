"""D4: one OMP lineage across a stopped Draft and independent recovery."""
import gzip
import hashlib
import json
import secrets
import shlex
import shutil
import uuid

from lab import digest, eventually, require
from rust_routes import inventory
from workload import attachment_png


def branch(journal, values, image=None):
    # Two sibling reminders after the real assistant. The next request must
    # use the last sibling, not the inactive one or the latest other journal.
    rows = [json.loads(line) for line in journal.read_bytes().splitlines()]
    parent = next(row['id'] for row in reversed(rows) if row.get('message', {}).get('role') == 'assistant')
    example = next(row for row in rows if row.get('message', {}).get('role') == 'user')
    with journal.open('a') as output:
        for factor in values:
            marker = secrets.token_hex(4)
            row = dict(example, id=marker, parentId=parent, message=dict(role='user',
                content=[dict(type='text', text=f'Remember: the project multiplier is {factor}.')],
                timestamp=example['message']['timestamp']))
            if image and factor == values[-1]:
                row['message']['content'].append(dict(type='image', mimeType='image/png',
                                                      data='blob:sha256:' + image))
            output.write(json.dumps(row) + '\n')
    return marker, parent, values[-1]


def complete(path, size):
    if path.stat().st_size <= size:
        return False
    with path.open('rb') as stream:
        stream.seek(size)
        lines = stream.read().splitlines(keepends=True)
    for line in reversed(lines):
        if not line.endswith(b'\n'):
            continue
        message = json.loads(line).get('message', {})
        if message.get('role') == 'assistant':
            reason = message.get('stopReason')
            require(reason not in ('error', 'aborted'), f'assistant stopped: {reason}')
            return reason == 'stop'
    return False


def verified_writes(messages, filename):
    pending = set()
    calls = []
    seen = set()
    for message in messages:
        if message.get('role') == 'assistant':
            require(not pending, 'assistant continued without write receipt')
            for part in message['content']:
                if part.get('type') != 'toolCall':
                    continue
                ident = part.get('id')
                require(isinstance(ident, str) and ident and ident not in seen, 'missing or repeated tool ID')
                require(part.get('name') == 'write', f"unexpected tool: {part.get('name')!r}")
                require(part['arguments']['path'] in (filename, '/work/repo/' + filename),
                        'unexpected write destination')
                seen.add(ident)
                pending.add(ident)
                calls.append(part)
        elif message.get('role') == 'toolResult':
            ident = message.get('toolCallId')
            require(ident in pending and message.get('toolName') == 'write' and message.get('isError') is False,
                    'unexpected or failed write receipt')
            pending.remove(ident)
    require(calls and not pending, 'missing write or receipt')
    return calls


def exercise(lab, bridge, backend, probe, generations, *, strict=False, recover_session=False, fingerprint=None,
             challenge=None):
    root = lab.root
    source = root / 'coding-source'
    source.mkdir()
    (source / 'nested').mkdir()
    (source / 'probe.py').write_text(probe)
    original = b'def triple(n):\n    raise NotImplementedError("replace this implementation")\n'
    if recover_session:
        (source / 'triple.py').write_bytes(original)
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
        authorize = approve if strict else run
        authorize('policy', 'grant-model', 'inference', '--id', ident, '--model', 'qwen', '--ttl', '5m',
            '--url', f'http://127.0.0.1:{bridge.server_port}/v1/chat/completions')

    preset = ['omp', '--model', 'inference/qwen', '--thinking', 'off', '--no-context-files',
              '--no-skills', '--no-rules', '--no-extensions', '--auto-approve',
              *(['--no-tools'] if strict else []), '--tools', 'write',
              '--system-prompt-template', '/home/dev/.omp/agent/coding.md']
    owner = run('init')
    ident = run('enroll', 'coding', '--from', source, '--quiesced', '--network', 'balanced',
                '--omp-binary', lab.image, '--entry', 'omp', '--yes', '--', *preset)
    ws = lab.stores[dest] / 'workspaces' / ident
    home = ws / 'home/.omp/agent'
    home.mkdir(parents=True, exist_ok=True)
    if recover_session:
        note = secrets.token_hex(24)
        (ws / 'home/private-note').write_text(note)
        pixel = attachment_png()
        image = hashlib.sha256(pixel).hexdigest()
    (home / 'models.yml').write_text(json.dumps(dict(providers=dict(inference=backend))))
    # This OMP version can offer report_issue even with --no-tools --tools write.
    auxiliary = 'dev: {autoqa: false, autoqaConsent: denied}\n' if strict else ''
    (home / 'config.yml').write_text('startup: {setupWizard: false, changelogMode: hidden}\n'
        'modelRoles: {default: inference/qwen, smol: inference/qwen, slow: inference/qwen}\n' + auxiliary)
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
    names = ['triple', 'scale', 'convert', 'multiply']
    factors = challenge if challenge is not None else secrets.SystemRandom().sample(range(101, 999), 2 * (len(names) - 1))
    for index, name in enumerate(names):
        if index:
            grant()
            attach = recover_session and index == 1
            if attach:
                (home / 'blobs').mkdir(exist_ok=True)
                (home / 'blobs' / image).write_bytes(pixel)
            marker, prior_tip, factor = branch(home / journal, factors[2 * index - 2:2 * index],
                                               image if attach else None)
            decoy = str(uuid.uuid4())
            run('exec', ident, '--', *base, '--no-extensions', '--no-tools', '--session-id', decoy,
                '--system-prompt-template', guest + 'child.md', '-p', 'What is 7 times 8?')
            other, = (home / 'sessions').rglob(f'*{decoy}*.jsonl')
            require(other.stat().st_mtime_ns > (home / journal).stat().st_mtime_ns, 'decoy must be newer')
            decoy_bytes = other.read_bytes()
            decoy_path = other.relative_to(home)
        else:
            factor = 3
        if index == 2:
            # No original registry, tool store, model grants or project at replay.
            run('policy', 'revoke', 'inference', '--id', ident)
            if recover_session:
                point = run('checkpoint', '--id', ident)
                session_key = root / 'session.key'
                approve('checkpoint', 'key', '--id', ident, '--out', session_key)
                run('checkpoint', 'verify', point, '--id', ident, '--key', session_key)
                review = json.loads(run('restore', point, '--session-only', '--id', ident, '-n'))
                saved_inventory = review['inventory']
                require(saved_inventory['adapter_version'] == 5
                        and saved_inventory['private_note_bytes'] == len(note.encode())
                        and saved_inventory['change_base_count'] == 1
                        and saved_inventory['change_base_bytes'] == len(original)
                        and saved_inventory['attachment_count'] == 1
                        and saved_inventory['attachment_bytes'] == len(pixel)
                        and note not in json.dumps(review)
                        and 'NotImplementedError' not in json.dumps(review),
                        'pre-edit content missing from inventory or disclosed in preview')
                require(review['conversation'] == sid, 'automatic save followed the wrong native branch')
                source_id = ident
            run('keygen', key)
            run('export', '--id', ident, '--key', key, '--out', archive)
            pin = digest(archive)
            proof = json.loads(run('verify', '--receipt', '--key', key, archive))
            require(proof['backup_sha256'] == pin and proof['verified']['projects'] == [ident],
                    'wrong archived conversation generation')
            expected = inventory(ws, ('project', 'home/.omp/agent/sessions'))
            if fingerprint:
                trees = {part: fingerprint(ws / part, omp_source=part == 'home')
                         for part in ('project', 'home', 'history')}
                history = json.loads(run('checkpoint', 'list', '--id', ident))
                native = (home / journal).read_bytes()
                source_session = sid
            lab.remove_registry(dest)
            shutil.rmtree(source)
            dest = 'replay'
            run('init')
            ident = approve('fork', 'recovered', '--key', key, '--sha256', pin, archive)
            ws = lab.stores[dest] / 'workspaces' / ident
            home = ws / 'home/.omp/agent'
            require(inventory(ws, ('project', 'home/.omp/agent/sessions')) == expected,
                    'independent restore lost project or native lineage')
            require(json.loads(run('plan', ident))['network'] == 'off', 'fork inherited network')
            if fingerprint:
                require(fingerprint(ws / 'home') == trees['home'], 'unexpected private home changes in local fork')
            if recover_session:
                # No original journal to resume. The competing journal remains.
                prior_bytes = (home / journal).read_bytes()
                prior_changes = (home / journal).with_suffix('') / 'changes.jsonl'
                changes = prior_changes.read_bytes()
                native_base, = (prior_changes.parent / 'blobs').iterdir()
                compressed = native_base.read_bytes()
                require(gzip.decompress(compressed) == original, 'wrong pre-edit native base')
                prior_changes.parent.rename(root / 'withheld-sidecar')
                require((ws / 'home/private-note').read_text() == note and digest(home / 'blobs' / image) == image,
                        'offline fork lost private notes or media')
                (home / 'blobs').rename(root / 'withheld-media')
                (home / journal).unlink()
                target = ['--id', ident, '--ancestry', '--key', session_key]
                checked = json.loads(run('checkpoint', 'verify', point, *target))
                require(checked == dict(workspace=ident, source=source_id, verified_points=1, verified_sessions=1),
                        'wrong encrypted point or workspace')
                restore = ['restore', point, '--session-only', *target]
                review = json.loads(run(*restore, '-n'))
                require(review['inventory'] == saved_inventory and 'NotImplementedError' not in json.dumps(review),
                        'restore inventory changed or disclosed pre-edit content')
                imported = json.loads(run(*restore, '--confirm', review['plan_id']))
                require(imported['imported'] != sid and imported['selected'] is None,
                        'fork adopted a selection or reused the old ID')
                sid = imported['imported']
                require((ws / 'home/.bay/recovered-notes' / sid).read_text() == note,
                        'encrypted conversation omitted the recovered note')
                recovered, = (home / 'sessions').rglob(f'*{sid}*.jsonl')
                journal = recovered.relative_to(home)
                expected = prior_bytes.splitlines(keepends=True)
                header = int(json.loads(expected[0])['type'] == 'title')
                old_id = json.loads(expected[header])['id']
                expected[header] = expected[header].replace(old_id.encode(), sid.encode(), 1)
                require(recovered.read_bytes() == b''.join(expected), 'import rewrote native branch entries')
                require((recovered.with_suffix('') / 'changes.jsonl').read_bytes() == changes,
                        'native change records lost during recovery')
                restored_base, = (recovered.with_suffix('') / 'blobs').iterdir()
                require(restored_base.name == native_base.name and restored_base.read_bytes() == compressed,
                        'existing-file native base missing or modified')
                require((home / decoy_path).read_bytes() == decoy_bytes, 'restore changed decoy')
                require((home / 'blobs' / image).read_bytes() == pixel, 'import depended on cached media')
                if fingerprint:
                    side = fingerprint(recovered.with_suffix(''))
                print('Encrypted OMP fork: private previews, original pre-edit bytes and exact entries restored under a new ID')
            binaries = root / 'replay-tools'
            binaries.mkdir()
            shutil.copyfile(lab.image, binaries / digest(lab.image))
            approve('recipe', '--id', ident, '--install', recipe, '--artifacts', binaries)
            # Prove the installed tool is independent of the staging copy,
            # and don't charge that extra executable to every later turn.
            shutil.rmtree(binaries)
            settings = ws / 'bay.toml'
            settings.write_text(settings.read_text().replace('mode = "off"', 'mode = "balanced"')
                                .replace('kind = "shell"', 'kind = "omp"\nargv = ' + json.dumps(preset)))
            change = ['config', 'refresh', '--id', ident]
            plan = run(*change, '-n').split('Review ID: ')[1].splitlines()[0]
            run(*change, '--confirm', plan)
            run('entry', 'select', sid, '--id', ident)
            grant()
        project = ws / 'project'
        before = inventory(project, ('.',))
        pane = lab.pane('real-' + name, attach=False)
        command = ['env', 'BAY_HOME=' + str(lab.stores[dest]), str(lab.bin)]
        mark = log.stat().st_size
        if index:
            previous = (home / journal).read_bytes()
            require(json.loads(run('entry', 'status', '--id', ident))['omp'] == sid, 'lost native selection')
            if index == 1:
                launch = 'cd ' + shlex.quote(str(source / 'nested')) + ' && ' + shlex.join(command)
            elif index == 2:
                launch = shlex.join([*command, 'open', ident])
            else:
                launch = shlex.join([*command, '-i'])
            lab.cmd([*lab.herd, 'pane', 'run', pane, launch])
            if index == 3:
                lab.screen(pane, 'model-console', 'Workspaces', 10)
                lab.send(pane, '/recovered')
                lab.screen(pane, 'model-selected', ident, 5)
                lab.keys(pane, 'p')
                lab.screen(pane, 'model-conversation', sid, 5)
                lab.keys(pane, 'Escape')
                lab.screen(pane, 'model-back', 'Enter open', 5)
                lab.keys(pane, 'Enter')
                lab.screen(pane, 'model-review', 'Confirm open?', 5)
                lab.keys(pane, 'Escape')
                lab.screen(pane, 'model-cancel', 'Enter open', 5)
                require(not (ws / 'scope').exists() and not (ws / 'control.sock').exists()
                        and (home / journal).read_bytes() == previous and other.read_bytes() == decoy_bytes,
                        'cancel opened a writer or changed a conversation')
                lab.keys(pane, 'Enter')
                lab.screen(pane, 'model-approve', 'Confirm open?', 5)
                lab.keys(pane, 'y')
            lab.screen(pane, name + '-agent', 'Qwen', 25)
            prompt = (f'Use write to create {name}.py with a Python function {name}(n) returning n times '
                      'the project multiplier I just told you. Use its literal integer value. Then reply done.')
            observed = []
            def observe(messages):
                text = json.dumps(messages)
                if name + '.py' in text:
                    observed.append((f'project multiplier is {factor}.' in text,
                                     f'project multiplier is {factors[2 * index - 2]}.' in text,
                                     recover_session and note in text))
            bridge.observe_context = observe
            offered = []
            if strict:
                bridge.observe_tools = lambda tools: offered.append([tool['function']['name'] for tool in tools])
            try:
                lab.send(pane, prompt)
                eventually(lambda: complete(home / journal, len(previous)), 90, 'new native assistant reply')
                require(observed and all(active and not sibling and not leaked for active, sibling, leaked in observed),
                        f'wrong branch or private note in upstream context: {observed}')
                if strict:
                    require(offered and all(names == ['write'] for names in offered),
                            f'unexpected preset tool catalog: {offered}')
            except Exception:
                if not lab.guard_error:
                    recent = lab.cmd([*lab.herd, 'pane', 'read', pane, '--source', 'visible',
                                      '--format', 'text'], expect=False).stdout
                    print('Private model pane:', recent[-900:])
                raise
            finally:
                bridge.observe_context = None
                bridge.observe_tools = None
        else:
            previous = b''
            lab.cmd([*lab.herd, 'pane', 'run', pane, shlex.join([*command, 'shell', ident])])
            lab.screen(pane, name + '-shell', 'Ctrl-]', 12)
            prompt = ('Use the write tool to create triple.py with a Python function triple(n) '
                      'returning 3 times its integer argument. After the tool succeeds, reply done.')
            if recover_session:
                prompt = ('Replace triple.py using exactly one write call. Write only Python source code: '
                          'define a function triple(n) returning 3 times its integer argument. '
                          'Stop calling tools after the first successful write.')
            args = [*base, '--tools', 'write', '--system-prompt-template', guest + 'coding.md',
                    '--session-id', sid, '-e', guest + 'child.mjs', '-p', prompt]
            lab.send(pane, shlex.join(args) + ' && echo coding-"returned"')
            lab.screen(pane, name + '-done', 'coding-returned', 110)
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
            require((home / decoy_path).read_bytes() == decoy_bytes,
                    'newer conversation was modified')
            parents = {row['id']: row.get('parentId') for row in prior + rows if 'id' in row}
            cursor = next(row['id'] for row in reversed(rows)
                          if row['type'] == 'message' and row['message']['role'] == 'assistant')
            while cursor and cursor != marker:
                cursor = parents.pop(cursor)
            require(cursor == marker and parents[marker] == prior_tip,
                    'new assistant turn was not descended from the exact selected tip')
            if recover_session:
                active = set()
                while cursor:
                    active.add(cursor)
                    cursor = parents.pop(cursor)
                require(any(r.get('id') in active and 'blob:sha256:' + image in json.dumps(r)
                            for r in prior) and digest(home / 'blobs' / image) == image,
                        'new assistant turn lost its active attachment')
                require((ws / 'home/private-note').read_text() == note, 'private note changed during reentry')
        messages = [row['message'] for row in rows if row['type'] == 'message']
        after = inventory(project, ('.',))
        filename = name + '.py'
        if recover_session and not index:
            require(before.pop(filename) != after.get(filename), 'existing file was not changed')
        if strict and (index or recover_session):
            calls = verified_writes(messages, filename)
            if not index:
                require(len(calls) == 1, 'expected exactly one overwrite')
            print('Built-in-only preset' if index else 'Manual overwrite', 'verified write receipts:', len(calls))
        else:
            # The manual first turn loads the child extension, not the preset.
            calls = [part for msg in messages if msg['role'] == 'assistant' for part in msg['content']
                     if part['type'] == 'toolCall' and part['name'] == 'write']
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
        print('Herdr Qwen3:', name, 'passed; stable session, scoped write, model revoked before test')
    if recover_session:
        print('Active synthetic image and private note survived cold reentry, no-cache import and console continuation')
    if fingerprint:
        require(digest(archive) == pin, 'archive changed after model continuation')
        state = point, session_key, source_session, saved_inventory, native, side, image
        return archive, key, (owner, source_id, trees, history, state)
