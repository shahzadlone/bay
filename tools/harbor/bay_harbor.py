"""Host-only Harbor provider for reviewed Process Trials and optional local inference."""
import asyncio
import hashlib
import json
import os
from pathlib import Path
import stat
import struct
import tempfile
import uuid

from harbor.environments.base import BaseEnvironment, ExecResult
from harbor.environments.capabilities import EnvironmentCapabilities, EnvironmentResourceCapabilities
from harbor.models.task.config import NetworkMode, TaskOS

MAX = 8 << 20
ROOT = '/work/repo'


def frame(kind, data):
    if kind == 1:
        data = json.dumps(data, separators=(',', ':')).encode()
    if len(data) > (65536 if kind == 1 else MAX):
        raise ValueError('oversized Bay request')
    return struct.pack('>BI', kind, len(data)) + data


async def receive(stream, expected):
    kind, size = struct.unpack('>BI', await stream.readexactly(5))
    if kind != expected or size > (65536 if kind == 1 else MAX):
        raise RuntimeError('invalid Bay frame')
    data = await stream.readexactly(size)
    return json.loads(data) if kind == 1 else data


def relative(name):
    if name.startswith(ROOT + '/'):
        name = name[len(ROOT)+1:]
    if any(p in ('', '.', '..') for p in name.split('/')) or '\\' in name:
        raise ValueError('select a path inside /work/repo')
    return name


def encode(source, dest, directory):
    root = Path(source)
    if root.resolve(strict=True) != root.absolute() or root.is_dir() != directory:
        raise ValueError('invalid upload root')
    entries, data = [], bytearray()
    paths = [root]
    if directory:
        for path in root.rglob('*'):
            if len(paths) >= 1024:
                raise ValueError('too many entries')
            paths.append(path)
        paths.sort(key=lambda p: '' if p == root else p.relative_to(root).as_posix())
    for path in paths:
        info = path.lstat()
        name = '' if path == root else path.relative_to(root).as_posix()
        if stat.S_ISDIR(info.st_mode):
            entries.append(dict(kind='directory', path=name, mode=0o700))
        elif stat.S_ISREG(info.st_mode) and info.st_nlink == 1:
            with path.open('rb') as stream:
                part = stream.read(MAX - len(data) + 1)
            if len(data) + len(part) > MAX:
                raise ValueError('oversized transfer')
            data.extend(part)
            entries.append(dict(kind='file', path=name, mode=0o600 | (info.st_mode & 0o100),
                                bytes=len(part), sha256=hashlib.sha256(part).hexdigest()))
        else:
            raise ValueError('unsupported upload entry')
    return dict(path=relative(dest), entries=entries), data


def decode(bundle, data, dest, directory):
    target = Path(dest)
    entries = bundle['entries']
    if not entries or entries[0]['path'] or (entries[0]['kind'] == 'directory') != directory:
        raise ValueError('unexpected result type')
    if target.is_symlink() or target.exists() or target.parent.resolve() != target.parent.absolute():
        raise ValueError('use a new destination in a private host directory')
    with tempfile.TemporaryDirectory(dir=target.parent) as tmp:
        root = Path(tmp) / 'payload'
        cursor = 0
        for index, row in enumerate(entries):
            path = root if not index else root / relative(row['path'])
            if row['kind'] == 'directory':
                path.mkdir(mode=0o700)
            elif row['kind'] == 'file':
                end = cursor + row['bytes']
                payload = memoryview(data)[cursor:end]
                if end > len(data) or end < cursor or hashlib.sha256(payload).hexdigest() != row['sha256']:
                    raise ValueError('invalid result digest')
                with path.open('xb') as file:
                    file.write(payload)
                path.chmod(0o600)  # Never activate a downloaded executable.
                cursor = end
            else:
                raise ValueError('unexpected result entry')
        if cursor != len(data):
            raise ValueError('unexpected bytes')
        # Linux renameat2: never overwrite a concurrent collector's output.
        import ctypes
        libc = ctypes.CDLL(None, use_errno=True)
        if libc.renameat2(-100, os.fsencode(root), -100, os.fsencode(target), 1):
            raise OSError(ctypes.get_errno(), 'cannot publish result')


class BayEnvironment(BaseEnvironment):
    @staticmethod
    def type():
        return 'bay'

    @property
    def capabilities(self):
        return EnvironmentCapabilities(disable_internet=True, network_allowlist=True,
                                       network_allowlist_ipv4_addresses=True)

    @classmethod
    def resource_capabilities(cls):
        return EnvironmentResourceCapabilities()

    def __init__(self, *, bay, registry, parent, point, paths, ttl, approval, tools=(), model=None, **kwargs):
        self.binary = str(Path(bay).resolve(strict=True))
        self.host_env = {'BAY_HOME': str(Path(registry).resolve(strict=True)), 'PATH': '/usr/bin:/bin'}
        self.spec = dict(parent=parent, point=point, paths=paths, ttl=ttl, approval=approval)
        self.required = ['trial_lifecycle', 'trial_batch', 'transfer']
        if tools:
            self.spec['tools'] = list(tools)
            self.required.append('trial_tools')
        if model is not None:
            self.spec['model'] = model
            self.required.append('trial_model')
        self.attempt = str(uuid.uuid4())
        self.target = None
        self.retired = False
        self.provisioned = False
        self.guard = asyncio.Lock()
        if kwargs.get('persistent_env') or kwargs['task_env_config'].env:
            raise ValueError('host variables are not delegated')
        super().__init__(**kwargs)

    def _validate_definition(self):
        cfg = self.task_env_config
        if any(self.environment_dir.iterdir()) or cfg.docker_image or self._mounts:
            raise ValueError('use an empty definition and a reviewed Bay checkpoint')
        mode = NetworkMode.ALLOWLIST if 'model' in self.spec else NetworkMode.NO_NETWORK
        hosts = ['127.0.0.1'] if 'model' in self.spec else []
        if (cfg.os != TaskOS.LINUX or self.network_policy.network_mode != mode
                or self.network_policy.allowed_hosts != hosts or cfg.network_mode != mode
                or (cfg.allowed_hosts or []) != hosts):
            raise ValueError('explicit offline Linux or reviewed loopback model only')
        if any(x is not None for x in (cfg.cpus, cfg.memory_mb, cfg.storage_mb, cfg.gpus, cfg.tpu)):
            raise ValueError('resource overrides not supported')
        if cfg.healthcheck or cfg.mcp_servers or cfg.skills_dir or cfg.workdir not in (None, ROOT):
            raise ValueError('unsupported setup')

    async def _call(self, action, data=b''):
        request = str(uuid.uuid4())
        message = frame(1, dict(request=request, action=action)) + frame(2, data)
        p = await asyncio.create_subprocess_exec(self.binary, 'adapter', env=self.host_env,
                stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE)
        try:
            p.stdin.write(frame(1, dict(major=1, required=self.required)))
            hello = await receive(p.stdout, 1)
            if hello['major'] != 1 or not set(self.required) <= set(hello['features']):
                raise RuntimeError('wrong Bay protocol')
            p.stdin.write(message)
            await p.stdin.drain()
            p.stdin.close()
            reply = await receive(p.stdout, 1)
            out, err = await receive(p.stdout, 3), await receive(p.stdout, 4)
            if await p.wait() or reply['request'] != request:
                raise RuntimeError('Bay response mismatch')
            if action['op'] == 'cancel' and reply['state'] == 'setup_failed':
                # The other pipe may still be creating its operation journal.
                return reply, out, err
            if reply['state'] == 'timed_out':
                raise TimeoutError('Bay command deadline')
            if reply['state'] not in ('ready', 'exited', 'collected', 'cancel_requested', 'cancelled'):
                raise RuntimeError('Bay: ' + reply['state'])
            return reply, out, err
        finally:
            p.stdin.close()
            if p.returncode is None:
                # A cancelled download may have filled the pipe. Waiting for
                # process exit before consuming the remaining bytes can deadlock.
                while await p.stdout.read(65536):
                    pass
                await p.wait()

    async def start(self, force_build=False):
        async with self.guard:
            if force_build or self.retired:
                raise ValueError('a new environment is required')
            job = asyncio.create_task(self._call(dict(op='provision', operation=self.attempt, **self.spec)))
            try:
                reply, _, _ = await asyncio.shield(job)
            except asyncio.CancelledError:
                result, = await asyncio.gather(job, return_exceptions=True)
                if not isinstance(result, BaseException) and not self.provisioned:
                    self.provisioned = True
                    await self._dispose()
                raise
            self.target = reply['target']
            self.provisioned = True
            if self.target['workspace'] != self.attempt:
                raise RuntimeError('Trial identity mismatch')

    async def _dispose(self):
        await self._call(dict(op='dispose', operation=self.attempt, approval=self.spec['approval']))
        self.retired = True

    async def stop(self, delete=True):
        async with self.guard:
            if delete and not self.retired and self.provisioned:
                await self._dispose()
            self.target = None

    def _active(self):
        if self.target is None:
            raise RuntimeError('start a Trial first')
        return self.target

    async def _run(self, task, data=b''):
        operation = str(uuid.uuid4())
        action = dict(op='run', target=self._active(), operation=operation, task=task)
        job = asyncio.create_task(self._call(action, data))
        try:
            return await asyncio.shield(job)
        except asyncio.CancelledError:
            try:
                while not job.done():
                    reply, _, _ = await self._call(dict(op='cancel', target=self.target, operation=operation))
                    if reply['state'] != 'setup_failed':
                        break
                    await asyncio.wait([job], timeout=0.05)
            finally:
                await asyncio.gather(job, return_exceptions=True)
            raise

    async def exec(self, command, cwd=None, env=None, timeout_sec=None, user=None):
        if cwd not in (None, ROOT) or env or user not in (None, 'dev', 1000):
            raise ValueError('unsupported working directory, environment or user')
        seconds = 300 if timeout_sec is None else timeout_sec
        if not 0 < seconds <= 300:
            raise ValueError('deadline must be between 1 and 300 seconds')
        async with self.guard:
            reply, out, err = await self._run(dict(kind='exec', argv=['/bin/bash', '-c', command],
                                                    timeout_ms=int(seconds * 1000), limit=MAX))
            receipt = reply['receipt']
            if receipt['stdout_truncated'] or receipt['stderr_truncated'] or receipt['code'] is None:
                raise RuntimeError('incomplete Bay result')
            return ExecResult(stdout=out.decode(), stderr=err.decode(), return_code=receipt['code'])

    async def _upload(self, path, name, directory):
        async with self.guard:
            bundle, data = await asyncio.to_thread(encode, path, name, directory)
            await self._run(dict(kind='upload', bundle=bundle), data)

    async def _download(self, name, path, directory):
        async with self.guard:
            action = dict(op='download', target=self._active(), path=relative(name))
            job = asyncio.create_task(self._call(action))
            try:
                reply, data, _ = await asyncio.shield(job)
            except asyncio.CancelledError:
                await asyncio.gather(job, return_exceptions=True)
                raise
            await asyncio.to_thread(decode, reply['bundle'], data, path, directory)

    async def upload_file(self, source_path, target_path):
        await self._upload(source_path, target_path, False)

    async def upload_dir(self, source_dir, target_dir):
        await self._upload(source_dir, target_dir, True)

    async def download_file(self, source_path, target_path):
        await self._download(source_path, target_path, False)

    async def download_dir(self, source_dir, target_dir):
        await self._download(source_dir, target_dir, True)
