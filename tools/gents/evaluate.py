"""Run a single synthetic case through the patched rc8 evaluator, not a substitute grader."""
import json
from pathlib import Path
import subprocess


CANARY = 'sha256:3b119b3c3ab6ca3b4fb5884e2fe2556f019e80fcc97c358f179e77a3223e1eb7'


def definition(root, prompt, setup):
    root.mkdir()
    manifest = dict(manifest_version=1, name='bay_math', version='1.0.0', authors=['Bay'],
                    description='Local arithmetic', config='pack_config.json',
                    assets=['README.md', 'pack_config.json', 'case.json'])
    subject = dict(kind='agent', inference_slots=['primary'])
    suite = dict(definition_id='bay_math', subject=subject, comparability_version=1, cases=['./case.json'])
    check = dict(check='final_message_matches', tier='acceptance', params={'all': [{'matches': r'^\s*42\s*$'}]})
    case = dict(case_id='double', split='validation', stages=[dict(stage_id='ask', prompt=prompt, checks=[check])])
    (root / 'README.md').write_text('Synthetic local arithmetic. No tools required.\n')
    (root / 'manifest.json').write_text(json.dumps(manifest))
    node = dict(node_did=setup['node_did'])
    selection = dict(node, default_agent_did=setup['default_agent_did'])
    config = dict(node=node, default_agent_selection=selection, eval_definitions=[suite])
    (root / 'pack_config.json').write_text(json.dumps(config))
    (root / 'case.json').write_text(json.dumps(case))


def evaluate(args, lab, inference):
    base = lab.root
    home = base / 'evaluator'
    registry = base / 'state'
    spec_file = base / 'spec.json'
    env = dict(lab.env, BAY_HOME=str(registry), GENTS_BAY_SPEC=str(spec_file))
    subject = args.checkout / 'crates/gents/tests/fixtures/eval_runner/canary_pack'
    runner = args.runner

    def run(*cmd, refuse=False):
        lab.admit()
        proc = subprocess.run(cmd, cwd=base, env=env, capture_output=True, timeout=125, text=True)
        if (proc.returncode == 0) == refuse:
            raise RuntimeError((cmd[:4], proc.stderr[-1800:], proc.stdout[-900:]))
        return proc.stdout.strip()

    run(args.bay, 'init')
    (base / 'seed/empty').mkdir(parents=True)
    parent = run(args.bay, 'enroll', 'synthetic', '--from', 'seed', '--network', 'balanced',
                 '--quiesced', '--gents-binary', args.gents, '--yes')
    run(args.bay, 'policy', 'grant-model', 'local', '--id', parent, '--model', 'qwen', '--ttl',
        '10m', '--url', f'http://127.0.0.1:{lab.port}/v1/chat/completions')
    preview = json.loads(run(args.bay, 'trial', 'create', '--id', parent, '--path', 'empty',
                             '--tool', 'gents', '--ttl', '600', '--model', 'local', '-n'))
    adapter = Path(__file__).resolve().parents[2] / 'scripts/rust-adapter.py'
    spec = dict(bay=str(args.bay), registry=str(registry), adapter=str(adapter), parent=parent,
                point='latest', ttl=600, model='local', approval=preview['plan_id'], synthetic_pack=CANARY)
    spec_file.write_text(json.dumps(spec))
    (base / 'work').mkdir()
    setup = run(runner, 'init', '--home', home, '--node-name', 'evaluator', '--tool-root', base / 'work',
                '--backend-preset', 'llama-cpp', '--model-name', 'qwen', '--tool-package', 'minimal',
                '--openai-wire-api', 'chat-completions', '--inference-url', 'http://127.0.0.1:48891/local/v1')
    definition(base / 'definition', inference['PROMPT'], json.loads(setup))
    run(runner, 'config', 'apply', '--root', base / 'definition', '--bind-node-did', 'home', '--home', home)
    cmd = [runner, 'utils', 'eval', 'run', 'bay_math', '--home', home, '--executor', 'bay',
           '--cell', f'local={subject}:canary', '--trials', '1', '--max-infra-retries', '0',
           '--trial-timeout', '90', '--run-id', 'bay-smoke', '--json']
    run(*cmd, '--scope', 'pooled', refuse=True)
    assert not json.loads(run(args.bay, 'trial', 'list'))
    log = lab.evidence / 'model.log'
    mark = log.stat().st_size
    run(*cmd, '--scope', 'dedicated')
    report = home / 'eval/runs/bay-smoke/report.json'
    cell, = json.loads(report.read_text())['report']['cells']
    slot, = cell['slots']
    if cell['counts']['pass'] + cell['counts']['fail'] != 1 or slot['score_bp'] is None:
        raise RuntimeError(('native evaluation produced no grade', slot['latest']))
    generations = inference['generations_since'](log, mark)
    receipt, = report.parent.rglob('bay-*.jsonl')
    final = json.loads(receipt.read_text().splitlines()[-1])
    assert final['code'] == 0 and final['state'] == 'exited'
    retired = registry / 'retired-trials' / (final['target']['workspace'] + '.receipt')
    inference['eventually'](retired.is_file, 10, 'native Trial disposal')
    assert not json.loads(run(args.bay, 'trial', 'list'))
    run(args.bay, 'policy', 'revoke', 'local', '--id', parent)
    print(json.dumps(dict(role='gents-eval', score_bp=slot['score_bp'], counts=cell['counts'],
                          generations=generations, disposed=True)))
