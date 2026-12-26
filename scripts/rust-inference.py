#!/usr/bin/env -S python3 -I
"""Real Gents local inference. No user registry, remote account or host project."""
import argparse
import asyncio
import json
import os
from pathlib import Path
import runpy
import signal
import subprocess
import sys
import tempfile
import time
import uuid

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'tests/e2e'))
from lab import FIX, Lab, eventually, require
from resume_fleet import gentle_gate

PROMPT = 'What is 21 times 2? Answer with just the number. Do not call any tools.'
TURN = '''
import os, subprocess, sys, time
assert not os.path.exists(sys.argv[4]) and not os.path.exists(os.path.expanduser('~/.gents'))
assert not os.environ.get('BAY_HOME')
start = time.monotonic()
subprocess.run(['gents', 'init', '--node-name', 'test', '--model-name', 'qwen',
    '--inference-url', sys.argv[5], '--tool-package', 'minimal',
    '--backend-preset', 'llama-cpp', '--openai-wire-api', 'chat-completions'],
    stdout=subprocess.DEVNULL, check=True, timeout=15)
''' + runpy.run_path(str(ROOT / 'scripts/rust-gents.py'))['NODE']
PROBE = '''
import json, socket, sys, urllib.error, urllib.request
assert socket.socket().connect_ex(('127.0.0.1',int(sys.argv[1]))) != 0
for route, model in [('other','qwen'), ('local','different')]:
    data = json.dumps(dict(model=model, messages=[dict(role='user', content='test')])).encode()
    req = urllib.request.Request('http://127.0.0.1:48891/'+route+'/v1/chat/completions', data,
                                 {'Content-Type':'application/json'})
    try:
        urllib.request.urlopen(req, timeout=3)
    except urllib.error.HTTPError as e:
        assert e.code == 403, e.code
    else:
        raise AssertionError('unapproved route')
'''


def native(lab, gents, home, project, command):
    # Keep the baseline outside Bay without ever running Gents in the user's environment.
    sock = lab.root / 'local.sock'
    relay = lab.background(['socat', f'UNIX-LISTEN:{sock},fork,mode=0600',
                            f'TCP4:127.0.0.1:{lab.port}'], 'relay.log')
    try:
        eventually(sock.is_socket, 5, 'private model socket')
        cmd = ['bwrap', '--die-with-parent', '--new-session', '--unshare-all', '--clearenv',
               '--ro-bind', '/usr', '/usr', '--symlink', 'usr/lib', '/lib', '--symlink', 'usr/lib', '/lib64',
               '--symlink', 'usr/bin', '/bin', '--dev', '/dev', '--proc', '/proc', '--tmpfs', '/tmp',
               '--bind', home, '/home/dev', '--bind', project, '/work/repo', '--chdir', '/work/repo',
               '--ro-bind', gents, '/opt/bay/bin/gents', '--ro-bind', sock, '/run/local.sock',
               '--setenv', 'HOME', '/home/dev', '--setenv', 'PATH', '/opt/bay/bin:/usr/bin',
               'bash', '-ec', 'socat TCP4-LISTEN:48891,bind=127.0.0.1,fork UNIX-CONNECT:/run/local.sock </dev/null >/dev/null & exec "$@"',
               'turn', *command]
        return lab.cmd(cmd, timeout=145).stdout
    finally:
        relay.terminate()
        relay.wait(timeout=5)


def generations_since(path, mark):
    with path.open('rb') as log:
        log.seek(mark)
        count = sum(b'print_timing:' in line and b'eval time =' in line
                    and b'prompt eval' not in line for line in log)
    require(count > 0, 'no confirmed token generation')
    return count


def comparison(lab, args):
    gentle_gate(lab)
    lab.begin_guard()
    lab.start_model()
    require(lab.port != 48891, 'fixture port collision')
    base = lab.root
    (base / 'canary').write_text('not for the agent')
    env = {'HOME': str(base / 'h'), 'BAY_HOME': str(base / 'registry'), 'PATH': '/usr/bin:/bin'}

    def cli(*argv, ok=True):
        lab.admit()
        result = subprocess.run([lab.bin, *argv], env=env, cwd=base, capture_output=True,
                                timeout=145, text=True)
        if (result.returncode == 0) != ok:
            model_log = (lab.evidence / 'model.log').read_text(errors='replace').splitlines()
            print('Inference diagnostics:', [s[:180] for s in model_log if 'POST ' in s or 'prompt' in s][-6:])
            raise RuntimeError((argv[:3], result.stderr[-2600:]))
        return result.stdout.strip()

    cli('init')
    parent = cli('enroll', 'template', '--empty', '--network', 'balanced', '--gents-binary', args.gents, '--yes')
    cli('exec', parent, '--', 'bash', '-ec', 'echo problem > input')
    for route in ('local', 'other'):
        cli('policy', 'grant-model', route, '--id', parent, '--model', 'qwen', '--ttl', '15m',
            '--url', f'http://127.0.0.1:{lab.port}/v1/chat/completions')
    create = ['trial', 'create', '--id', parent, '--path', 'input', '--tool', 'gents', '--model', 'local']
    review = json.loads(cli(*create, '-n'))
    assert review['review']['model']['model'] == 'qwen'
    protocol = runpy.run_path(str(ROOT / 'scripts/rust-adapter.py'))
    trial = str(uuid.uuid4())
    action = dict(op='provision', operation=trial, parent=parent, point='latest', paths=['input'],
                  tools=['gents'], model='local', ttl=3600, approval=review['plan_id'])
    with protocol['connect'](lab.bin, env, ['trial_lifecycle','trial_tools','trial_model']) as pipe:
        call = protocol['call']
        assert call(pipe, dict(action, model='other'))[0]['state'] == 'setup_failed'
        assert call(pipe, action)[0]['target']['workspace'] == trial
        assert call(pipe, dict(action, model=None))[0]['state'] == 'setup_failed'
    assert json.loads(cli('trial', 'inspect', trial))['network'] == 'local-model'
    execute = ['trial', 'exec', trial, '--']
    cli(*execute, 'python3', '-I', '-c', PROBE, str(lab.port))
    command = ['python3', '-I', '-c', TURN, '19221', 'turn', PROMPT, str(base / 'canary')]
    def cold_model(previous):
        lab.model.terminate()
        lab.model.wait(timeout=5)
        (lab.evidence / 'model.log').rename(lab.evidence / (previous + '.log'))
        lab.admit()
        lab.start_model()
        require(lab.port != 48891, 'fixture port collision')

    for role in ('trial', 'native'):
        lab.admit()
        if role == 'native':
            # Do not give the second run a warm KV cache from the first.
            cli('policy', 'revoke', '--all', '--id', parent)
            cli(*execute, 'touch', 'must-not-run', ok=False)
            assert not (base / 'registry/trials' / trial / 'project/must-not-run').exists()
            cli(*create, '--confirm', review['plan_id'], ok=False)
            cold_model('trial')
        mark = (lab.evidence / 'model.log').stat().st_size
        started = time.monotonic()
        if role == 'trial':
            location = base / 'registry/trials' / trial
            raw = cli(*execute, *command, 'http://127.0.0.1:48891/local/v1')
        else:
            location = base / 'native'
            home, project = location / 'home', location / 'project'
            home.mkdir(parents=True)
            project.mkdir()
            (project / 'input').write_text('problem\n')
            raw = native(lab, args.gents, home, project, [*command, 'http://127.0.0.1:48891/v1'])
        elapsed = time.monotonic() - started
        report = json.loads(raw)
        generations = generations_since(lab.evidence / 'model.log', mark)
        report.update(role=role, correct=report.pop('answer') == '42', wall_s=round(elapsed, 3),
                      generations=generations, private_kib=int(subprocess.check_output(
                          ['du', '-sk', location], env=env).split()[0]))
        lab.note('model-result', **report)
        print(json.dumps(report), flush=True)
    if args.harbor:
        cold_model('native')
        cli('policy', 'grant-model', 'local', '--id', parent, '--model', 'qwen', '--ttl', '5m',
            '--url', f'http://127.0.0.1:{lab.port}/v1/chat/completions')
        spec = dict(bay=lab.bin, registry=base / 'registry', parent=parent, paths=['input'],
                    ttl=3600, point='latest')
        agent = dict(spec, tools=['gents'], model='local', approval=json.loads(cli(*create, '-n'))['plan_id'])
        verifier = dict(spec, approval=json.loads(cli('trial', 'create', '--id', parent,
                                                    '--path', 'input', '-n'))['plan_id'])
        sys.path.insert(0, str(ROOT / 'tools/harbor'))
        os.environ['LITELLM_LOCAL_MODEL_COST_MAP'] = 'True'
        from local_grade import evaluate
        log = lab.evidence / 'model.log'
        mark = log.stat().st_size
        asyncio.run(evaluate(base, agent, verifier, PROMPT, TURN))
        print('Harbor generations:', generations_since(log, mark))
        cli('policy', 'revoke', 'local', '--id', parent)
    discard = ['trial', 'discard', trial]
    cli(*discard, '--confirm', json.loads(cli(*discard, '-n'))['plan_id'])
    assert not json.loads(cli('trial', 'list'))
    assert (base / 'canary').read_text() == 'not for the agent'
    print('Unapproved routes, changed grant, revocation, canary and cleanup passed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('bay', 'gents'):
        parser.add_argument('--'+name, type=lambda p: Path(p).resolve(strict=True), required=True)
    parser.add_argument('--harbor', action='store_true', help='also run the Harbor 0.28.0 model fixture')
    args = parser.parse_args()
    require(__debug__ and os.getuid() != 0, 'run unprivileged without -O')
    args.scenario, args.work_pilot, args.image = 'model', False, FIX / 'cache/qwen-verified.gguf'
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-model-') as tmp:
        os.environ['BAY_E2E_RUN_ROOT'] = tmp
        lab = Lab(args)
        lab.fleet = True
        def interrupt(*_):
            raise RuntimeError(lab.guard_error or 'interrupted')
        signal.signal(signal.SIGTERM, interrupt)
        try:
            comparison(lab, args)
        finally:
            try:
                lab.close()
            finally:
                lab.log.close()
        require(lab.guard_failure is None, 'resource admission failed')


if __name__ == '__main__':
    main()
