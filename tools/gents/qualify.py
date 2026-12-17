#!/usr/bin/env -S python3 -I
"""Compile the rc8 NodeControl slice and exercise it with real Bay and Gents processes."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import signal
import subprocess
import tempfile
import time


HERE = Path(__file__).resolve().parent
MANIFEST = '''
[workspace]
[package]
name = "gents-bay-check"
version = "0.1.0"
edition = "2021"
publish = false
[dependencies]
async-trait = "0.1"
futures = { version = "0.3", default-features = false, features = ["std"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
tokio = { version = "1", features = ["rt"] }
[profile.dev]
debug = false
'''


def build(checkout):
    cluster = checkout / 'crates/gents-eval/src/runner/cluster'
    source = (cluster / 'mod.rs').read_text()
    # Compile the unmodified trait and error enum rather than a lookalike. This
    # intentionally excludes the full Defra/Lean/desktop dependency graph.
    error = source[source.index('#[derive(Debug, Error)]'):source.index('/// If `error`')]
    node = source[source.index('#[async_trait]\npub trait NodeControl'):source.index('/// One node in')]
    project = checkout.parent / 'node-check'
    (project / 'src').mkdir(parents=True, exist_ok=True)
    (project / 'Cargo.toml').write_text(MANIFEST)
    (project / 'src/main.rs').write_text(f'''
use std::path::PathBuf;
use std::time::Duration;
use async_trait::async_trait;
use thiserror::Error;
{error}
{node}
#[path = {json.dumps(str(cluster / 'bay.rs'))}]
mod bay;
include!({json.dumps(str(HERE / 'check.rs'))});
''')
    subprocess.run(['cargo', 'build', '--offline', '-j3', '--target-dir', project / 'target'],
                   cwd=project, check=True)
    return project / 'target/debug/gents-bay-check'


def exercise(base, binary, bay, gents, port=None, model_log=None):
    state = base / 'state'
    env = {'PATH': '/usr/bin:/bin', 'HOME': str(base), 'BAY_HOME': str(state)}

    def run(*argv, timeout=60):
        result = subprocess.run(argv, env=env, cwd=base, capture_output=True, text=True, timeout=timeout)
        if result.returncode:
            raise RuntimeError(result.stderr[-1800:])
        return result.stdout.strip()

    run(bay, 'init')
    (base / 'template/empty').mkdir(parents=True)
    network = 'balanced' if port else 'off'
    parent = run(bay, 'enroll', 'node', '--from', base / 'template', '--network', network,
                 '--gents-binary', gents, '--quiesced', '--yes')
    # Publish the actual /work/repo WorkspaceRoot through the released CLI.
    # Only the new node's store moves, never the signing client's directory.
    setup = json.loads(run(bay, 'exec', parent, '--', 'gents', 'init', '--home',
                           '/home/dev/fixture', '--key-path', '/home/dev/fixture/node.key',
                           '--node-name', 'native', '--model-name', 'qwen', '--backend-preset',
                           'llama-cpp', '--openai-wire-api', 'chat-completions', '--desktop-home',
                           '/home/dev/operator', '--tool-root', '/work/repo', '--inference-url',
                           'http://127.0.0.1:48891/local/v1'))
    parent_home = state / 'workspaces' / parent / 'home'
    home = base / 'home'
    (parent_home / 'fixture').rename(home)
    route = []
    prompt = []
    if port:
        run(bay, 'policy', 'grant-model', 'local', '--id', parent, '--model', 'qwen', '--ttl',
            '15m', '--url', f'http://127.0.0.1:{port}/v1/chat/completions')
        route = ['--model', 'local']
        prompt = [inference['PROMPT']]
    preview = json.loads(run(bay, 'trial', 'create', '--id', parent, '--path', 'empty',
                             '--tool', 'gents', '--ttl', '600', *route, '-n'))
    spec = dict(registry=str(state), bay=str(bay), adapter=str(HERE.parents[1] / 'scripts/rust-adapter.py'),
                parent=parent, point='latest', ttl=600, approval=preview['plan_id'])
    if port:
        assert preview['review']['model']['model'] == 'qwen'
        spec['model'] = 'local'
    (base / 'spec.json').write_text(json.dumps(spec))
    (base / 'workspace').mkdir()
    (base / 'workspace/fixture').write_text('synthetic')
    init = json.loads((home / 'init.json').read_text())
    init['client_identity'] = str(parent_home / 'operator/cli')
    (base / 'client').mkdir()
    (base / 'client/init.json').write_text(json.dumps(init))
    init.update(home='/home/dev', tool_root='/work/repo', key_path='/home/dev/node.key')
    init.pop('client_identity', None)
    (home / 'init.json').write_text(json.dumps(init))
    env['AGENT_DID'] = setup['default_agent_did']
    if port:
        mark = model_log.stat().st_size
    trial = Path(run(binary, base / 'spec.json', gents, setup['node_did'], *prompt, timeout=110))
    if port:
        with model_log.open('rb') as log:
            log.seek(mark)
            generations = sum(b'print_timing:' in line and b'eval time =' in line
                              and b'prompt eval' not in line for line in log)
        assert generations > 0, 'no confirmed token generation'
        report = json.loads((base / 'turn.json').read_text())
        print(json.dumps(dict(report, generations=generations, role='BayNodeControl')))
        run(bay, 'policy', 'revoke', 'local', '--id', parent)
    deadline = time.monotonic() + 15
    while trial.exists() and time.monotonic() < deadline:
        time.sleep(0.05)
    assert trial.parent == state / 'trials' and not trial.exists()
    assert (state / 'retired-trials' / (trial.name + '.receipt')).is_file()
    assert (home / 'data').is_dir() and (base / 'workspace/fixture').read_text() == 'synthetic'
    receipts = (base / f'bay-{trial.name}.jsonl').read_text().splitlines()
    crash, stop, cancel = map(json.loads, receipts)
    assert all(r['target']['workspace'] == trial.name for r in (crash, stop, cancel))
    assert crash['code'] == 137 and stop['code'] == 0 and cancel['state'] == 'cancelled'
    assert not json.loads(run(bay, 'trial', 'list'))
    print('rc8 NodeControl: signed GraphQL, SIGKILL, same-DID restart, graceful shutdown, '
          'live drop, cancelled receipt, retained store and disposal passed')
    if not port:
        env['UNSAFE_OUTPUT'] = '1'
        retained = Path(run(binary, base / 'spec.json', gents, setup['node_did']))
        assert retained.parent == state / 'trials' and retained != trial
        assert (retained / 'home/data').is_dir() and not (base / 'home').exists()
        assert (retained / 'project/alias').is_symlink() and not (base / 'workspace').exists()
        assert not (retained / 'scope').exists()
        discard = [bay, 'trial', 'discard', retained.name]
        plan = json.loads(run(*discard, '-n'))
        run(*discard, '--confirm', plan['plan_id'])
        assert not json.loads(run(bay, 'trial', 'list'))
        print('Unsafe stage-out: no return, stopped private Trial retained, explicit discard passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('checkout', 'bay', 'gents'):
        parser.add_argument('--' + name, type=lambda path: Path(path).resolve(strict=True), required=True)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--model', action='store_true', help='launch the guarded local Qwen fixture')
    mode.add_argument('--model-port', type=int, help='port of an already guarded, exclusive local Qwen fixture')
    parser.add_argument('--model-log', type=Path, help='owned llama.cpp log (required with --model-port)')
    parser.add_argument('--runner', type=lambda p: Path(p).resolve(strict=True),
                        help='exercise utils eval run with a locally built patched Gents CLI and --model')
    args = parser.parse_args()
    if not __debug__ or os.geteuid() == 0:
        raise SystemExit('use an ordinary account without -O')
    os.umask(0o077)
    with args.gents.open('rb') as stream:
        if hashlib.file_digest(stream, 'sha256').hexdigest() != 'edc72d85f5a1bb1923fc0eca09077a1d9fd92b491e5e42ecb445546c0d882f72':
            raise SystemExit('expected pinned x86-64 Gents rc8 executable')
    if bool(args.model_port) != bool(args.model_log):
        parser.error('supply both --model-port and --model-log')
    if args.runner and not args.model:
        parser.error('--runner requires --model')
    if not args.runner:
        binary = build(args.checkout)
    if args.model or args.model_port:
        inference = runpy.run_path(str(HERE.parents[1] / 'scripts/rust-inference.py'))
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='gb-') as tmp:
        if not args.model:
            exercise(Path(tmp), binary, args.bay, args.gents, args.model_port, args.model_log)
        else:
            args.scenario, args.work_pilot = 'model', False
            args.image = inference['FIX'] / 'cache/qwen-verified.gguf'
            os.environ['BAY_E2E_RUN_ROOT'] = tmp
            lab = inference['Lab'](args)
            lab.fleet = True

            def interrupt(*_):
                raise RuntimeError(lab.guard_error or 'interrupted')

            signal.signal(signal.SIGTERM, interrupt)
            try:
                inference['gentle_gate'](lab)
                lab.begin_guard()
                lab.start_model()
                lab.admit()
                if args.runner:
                    runpy.run_path(str(HERE / 'evaluate.py'))['evaluate'](args, lab, inference)
                else:
                    exercise(Path(tmp), binary, args.bay, args.gents, lab.port, lab.evidence / 'model.log')
            finally:
                lab.close()
                lab.log.close()
