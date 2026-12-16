"""Exercise Harbor's real import_path factory without credentials or a model."""
import argparse
import asyncio
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from harbor.environments.factory import EnvironmentFactory
from harbor.models.task.config import EnvironmentConfig, NetworkMode, NetworkPolicy
from harbor.models.trial.paths import TrialPaths

sys.path.insert(0, str(Path(__file__).resolve().parent))


async def qualify(bay, base):
    root = base / 'registry'
    source = base / 'template'
    source.mkdir()
    (source / 'problem').write_text('21\n')
    definition = base / 'definition'
    definition.mkdir()
    env = {'HOME': str(base), 'PATH': '/usr/bin:/bin', 'BAY_HOME': str(root)}

    def cli(*argv):
        return subprocess.run([bay, *argv], check=True, cwd=source, capture_output=True,
                              env=env, text=True, timeout=10).stdout.strip()

    cli('init')
    parent = cli('enroll', 'template', '--from', '.', '--network', 'off', '--quiesced', '--yes')
    preview = json.loads(cli('trial', 'create', '--from', 'origin', '--path', 'problem', '--ttl', '90', '-n'))

    def make(role, *, network=NetworkMode.NO_NETWORK, hosts=None, model=None, **overrides):
        return EnvironmentFactory.create_environment_from_import_path(
            'bay_harbor:BayEnvironment', environment_dir=definition, environment_name='arithmetic',
            session_id=role, trial_paths=TrialPaths(trial_dir=base / role),
            task_env_config=EnvironmentConfig(network_mode=network, allowed_hosts=hosts, **overrides),
            network_policy=NetworkPolicy(network_mode=network, allowed_hosts=hosts or []),
            bay=bay, registry=root, model=model,
            parent=parent, paths=['problem'], ttl=90, point='origin', approval=preview['plan_id'])

    for unsupported in [dict(network=NetworkMode.PUBLIC), dict(cpus=1), dict(docker_image='unknown'),
                        dict(model='local'), dict(network=NetworkMode.ALLOWLIST, hosts=['127.0.0.1']),
                        dict(network=NetworkMode.ALLOWLIST, hosts=['192.0.2.1'], model='local')]:
        try:
            make('refuse', **unsupported)
        except ValueError:
            continue
        raise AssertionError('unsupported definition admitted')
    seed = base / 'initial-answer'
    seed.write_bytes(b'0')
    cases = [('noop', ':', 0), ('reference', 'echo $(( $(cat problem) * 2 )) > answer', 1)]
    for role, command, expected in cases:
        agent = make(role)
        verifier = make(role + '-grader')
        await agent.start(False)
        await verifier.start(False)
        try:
            assert agent.attempt != verifier.attempt
            await agent.upload_file(seed, 'answer')
            assert (await agent.exec(command)).return_code == 0
            await agent.stop(delete=False)
            await agent.start(False)
            collected = base / role
            await agent.download_file('/work/repo/answer', collected)
            assert (await verifier.exec('test ! -e answer')).return_code == 0
            await verifier.upload_file(collected, 'answer')
            grading = 'mkdir evidence; if test "$(cat answer)" = 42; then echo 1; else echo 0; fi > evidence/grade'
            assert (await verifier.exec(grading)).return_code == 0
            dest = base / (role + '-result')
            await verifier.download_dir('evidence', dest)
            await agent.upload_dir(dest, 'collected')
            assert (await agent.exec('cat collected/grade')).stdout == str(expected) + '\n'
            # The reference provider executes only these fixed, trusted fixture commands.
            ref = base / (role + '-native')
            ref.mkdir()
            (ref / 'problem').write_bytes((source / 'problem').read_bytes())
            (ref / 'answer').write_bytes(seed.read_bytes())
            subprocess.run(['/bin/bash', '-ec', command + '; ' + grading], cwd=ref,
                           env={'PATH': '/usr/bin:/bin'}, check=True, timeout=3)
            assert collected.read_bytes() == (ref / 'answer').read_bytes()
            assert (dest / 'grade').read_bytes() == (ref / 'evidence/grade').read_bytes()
            print(role, 'grade', expected, 'matched native answer and separate verifier evidence')
        finally:
            try:
                await agent.stop(True)
            finally:
                await verifier.stop(True)
    async def interrupt(coro):
        operation = asyncio.create_task(coro)
        await asyncio.sleep(0)  # Submit before cancelling, without waiting for a receipt.
        operation.cancel()
        try:
            await asyncio.wait_for(operation, 5)
        except asyncio.CancelledError:
            return
        raise AssertionError('cancellation lost')

    await interrupt(make('interrupted').start(False))
    assert not json.loads(cli('trial', 'list'))
    retained = make('retained')
    await retained.start(False)
    try:
        await retained.stop(delete=False)
        await interrupt(retained.start(False))
        await retained.start(False)
        await interrupt(retained.exec('sleep 15; touch late'))
        assert (await retained.exec('test ! -e late && cat problem')).stdout == '21\n'
        assert (await retained.exec('truncate -s 4194304 bulk')).return_code == 0
        await interrupt(retained.download_file('bulk', base / 'cancelled-download'))
        assert not (base / 'cancelled-download').exists()
        await retained.download_file('bulk', base / 'completed-download')
        assert (base / 'completed-download').stat().st_size == 4194304
    finally:
        await retained.stop(True)
    print('Harbor: cancelled creation removed, retained restart preserved, early command cancelled')
    missing = make('missing')
    await missing.start(False)
    try:
        try:
            await missing.download_file('absent', base / 'must-not-exist')
        except RuntimeError:
            assert not (base / 'must-not-exist').exists()
        else:
            raise AssertionError('absent evidence accepted')
        try:
            await missing.exec('sleep 10', timeout_sec=1)
        except TimeoutError:
            pass
        else:
            raise AssertionError('missed command deadline')
    finally:
        await missing.stop(True)
    assert not json.loads(cli('trial', 'list'))
    print('Harbor: unsupported definitions, missing evidence, timeout and cleanup passed')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bay', type=Path, required=True)
    args = parser.parse_args()
    if not __debug__ or os.geteuid() == 0:
        raise SystemExit('use unprivileged Python without -O')
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir='/tmp', prefix='bay-harbor-') as temp:
        asyncio.run(qualify(args.bay.resolve(strict=True), Path(temp)))
