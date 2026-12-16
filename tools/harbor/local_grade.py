"""Adapted arithmetic fixture; no installer, root access, or task-controlled model route."""
import json
import shlex

from harbor.agents.base import BaseAgent
from harbor.agents.factory import AgentFactory
from harbor.environments.factory import EnvironmentFactory
from harbor.models.agent.context import AgentContext
from harbor.models.task.config import EnvironmentConfig, NetworkMode, NetworkPolicy
from harbor.models.trial.paths import TrialPaths


class LocalGents(BaseAgent):
    """One signed Gents request in a fresh, prepared environment."""
    @staticmethod
    def name():
        return 'bay-local-gents'

    def version(self):
        return '1'

    def __init__(self, *, driver, canary, **kwargs):
        super().__init__(**kwargs)
        self.driver = driver
        self.canary = canary

    async def setup(self, environment):
        result = await environment.exec('test -x /opt/bay/bin/gents && test -S /run/bay/model.sock')
        if result.return_code != 0 or self.model_name != 'qwen':
            raise RuntimeError('requires the reviewed Gents and local Qwen fixture')

    async def run(self, instruction, environment, context):
        command = shlex.join(['python3', '-I', '-c', self.driver, '19221', 'turn', instruction,
                              str(self.canary), 'http://127.0.0.1:48891/local/v1'])
        result = await environment.exec(command, timeout_sec=90)
        if result.return_code:
            raise RuntimeError('no terminal answer: ' + result.stderr[-500:])
        report = json.loads(result.stdout)
        answer = report.pop('answer')
        if not isinstance(answer, str) or not answer.strip():
            raise RuntimeError('missing model output')
        context.metadata = report
        with (self.logs_dir / 'answer').open('x') as output:
            output.write(answer)


async def evaluate(base, agent_options, verifier_options, instruction, driver):
    directory = base / 'definition'
    directory.mkdir()

    def make(role, options, mode, hosts):
        return EnvironmentFactory.create_environment_from_import_path(
            'bay_harbor:BayEnvironment', environment_dir=directory, environment_name='arithmetic',
            session_id=role, trial_paths=TrialPaths(trial_dir=base / role),
            task_env_config=EnvironmentConfig(network_mode=mode, allowed_hosts=hosts or None),
            network_policy=NetworkPolicy(network_mode=mode, allowed_hosts=hosts), **options)

    subject = make('subject', agent_options, NetworkMode.ALLOWLIST, ['127.0.0.1'])
    grader = make('grader', verifier_options, NetworkMode.NO_NETWORK, [])
    logs = base / 'outputs'
    logs.mkdir()
    agent = AgentFactory.create_agent_from_import_path('local_grade:LocalGents', logs_dir=logs,
                model_name='qwen', driver=driver, canary=base / 'canary')
    context = AgentContext()
    try:
        await subject.start(False)
        await agent.setup(subject)
        await agent.run(instruction, subject, context)
    finally:
        await subject.stop(True)
    try:
        await grader.start(False)
        assert subject.attempt != grader.attempt
        await grader.upload_file(logs / 'answer', 'answer')
        check = await grader.exec('test ! -e /run/bay/model.sock && test ! -e /opt/bay/bin/gents '
                                  '&& test ! -e ~/.gents && test ! -e grade || exit 1; '
                                  'if printf 42 | cmp -s - answer; then echo 1; else echo 0; fi > grade')
        assert check.return_code == 0
        await grader.download_file('grade', base / 'verified-grade')
        grade = (base / 'verified-grade').read_text().strip()
        assert grade == str(int((logs / 'answer').read_bytes() == b'42'))
        print('Harbor: isolated Gents answer graded', grade, 'by separate offline verifier', context.metadata)
    finally:
        await grader.stop(True)
