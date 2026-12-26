"""Acceptance harness. All CLI children get an allowlisted environment and a new HOME."""
import concurrent.futures
import errno
import fcntl
import hashlib
import json
import os
from pathlib import Path
import secrets
import shlex
import shutil
import signal
import socket
import stat
import subprocess
import tempfile
import threading
import time
import urllib.request

BAY = Path(__file__).resolve().parents[2]
BUILD = BAY / '.build'
FIX = Path(os.environ.get('BAY_E2E_FIXTURES', BAY.parent / 'notes/experiments/bay/local/fixtures'))
if not FIX.is_absolute():
    raise ValueError('BAY_E2E_FIXTURES must be an absolute path to reviewed test assets')
GIB = 1024**3
QWEN = '1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32'


def require(condition, reason):
    if not condition:
        raise RuntimeError(reason)


class AdmissionError(RuntimeError):
    """Safe single-line reason, independent of private exception text and lab logs."""
    def __init__(self, reason, detail=None):
        self.reason = reason
        super().__init__(detail or reason)


def host_reserve(val):
    failures = []
    if not val['available_mib'] >= 5120:
        failures.append('host available memory below 5120 MiB')
    if not val['disk_free_mib'] >= 4096:
        failures.append('lab disk free below 4096 MiB')
    if not val['memory_full_avg10'] < 1:
        failures.append('host full memory PSI avg10 must be below 1%')
    if failures:
        raise AdmissionError('; '.join(failures), 'host reserve/pressure gate: '+str(val))


def digest(path):
    with path.open('rb') as fp:
        return hashlib.file_digest(fp, 'sha256').hexdigest()


def pin(source, dest, executable=False):
    # Build outputs are atomically replaced. Hold the chosen inode under the private run root.
    copied=None
    try:
        os.link(source, dest, follow_symlinks=False)
    except OSError as e:
        if e.errno != errno.EXDEV:
            raise
        with source.open('rb') as src, dest.open('xb') as dst:
            require(stat.S_ISREG(os.fstat(src.fileno()).st_mode), f'not a regular artifact: {source}')
            copied=hashlib.sha256()
            buf=memoryview(bytearray(1<<20))
            while n:=src.readinto(buf):
                chunk=buf[:n]; copied.update(chunk); dst.write(chunk)
        dest.chmod(0o500 if executable else 0o400)
    require(stat.S_ISREG(dest.lstat().st_mode), f'not a regular artifact: {dest}')
    locked=digest(dest)
    require(copied is None or copied.hexdigest()==locked,'copied input hash mismatch')
    return dest,locked


def eventually(probe, timeout, reason):
    deadline = time.monotonic() + timeout
    while True:
        result = probe()
        if result:
            return result
        if time.monotonic() >= deadline:
            raise RuntimeError('timed out: ' + reason)
        time.sleep(.3)


class Lab:
    def __init__(self, args):
        os.umask(0o077)
        run_root=os.environ.get('BAY_E2E_RUN_ROOT')
        if run_root is None:
            work = BUILD
            work.mkdir(exist_ok=True)
        else:
            work = Path(run_root)
            require(work.is_absolute() and work == work.resolve(strict=True), 'run root must be an existing absolute directory with no symlinks')
            st = work.stat()
            require(stat.S_ISDIR(st.st_mode) and st.st_uid == os.geteuid() and not st.st_mode & 0o077, 'run root must be an operator-owned private directory')
        self.root = Path(tempfile.mkdtemp(prefix='e', dir=work))
        self.evidence = self.root / 'proof'
        self.evidence.mkdir()
        self.log = (self.evidence/'events.jsonl').open('x', buffering=1)
        self.start = time.monotonic()
        self.lock = threading.Lock()
        self.bin = args.bay.resolve()
        self.image = args.image.resolve()
        self.model = self.herdr = self.desktop = None
        self.model_lock = None
        self.panes = {}
        self.launch_time = {}
        self.scenario = args.scenario
        self.work_pilot = args.work_pilot
        # Both capacity protocols need the same externally imposed cgroup limits.
        self.fleet = args.scenario in ('fleet', 'resident')
        self.guard_error = None
        self.guard_failure = None
        self.stopping = threading.Event()
        self.guard = None
        self.prefix = 'p'+secrets.token_hex(3)
        self.env = {'PATH':'/usr/bin:/bin', 'SHELL':'/bin/bash', 'LANG':'C.UTF-8',
                    'TERM':'xterm-256color', 'HOME':str(self.root/'h'), 'TMPDIR':str(self.root/'t'),
                    'BAY_HOME':str(self.root/'s'), 'BAY_MSB':str(FIX/'microtools/msb/msb'),
                    'GIT_CONFIG_NOSYSTEM':'1', 'GIT_CONFIG_GLOBAL':'/dev/null', 'HERDR_DISABLE_SOUND':'1'}
        for key, sub in [('XDG_CONFIG_HOME','c'),('XDG_RUNTIME_DIR','r'),('XDG_CACHE_HOME','cache'),
                         ('XDG_DATA_HOME','data'),('XDG_STATE_HOME','state')]:
            self.env[key] = str(self.root/sub)
        for key in ('HOME','TMPDIR','XDG_CONFIG_HOME','XDG_RUNTIME_DIR','XDG_CACHE_HOME','XDG_DATA_HOME','XDG_STATE_HOME'):
            Path(self.env[key]).mkdir(mode=0o700)
        self.registry = 's'
        self.stores = {k:self.root/k for k in ('s','d')}
        self.reuse = None
        self.herd = [FIX/'bin/herdr', '--session', 'e']
        self.sock = self.root/'c/herdr/sessions/e/herdr.sock'
        self.cg = Path('/sys/fs/cgroup')/Path('/proc/self/cgroup').read_text().strip().split('::')[-1].lstrip('/')
        print('Evidence:', self.evidence, flush=True)

    def note(self, event, **data):
        with self.lock:
            self.log.write(json.dumps(dict(t=round(time.monotonic()-self.start,3),event=event,**data))+'\n')

    def resources(self):
        mem = dict(line.split(':',1) for line in Path('/proc/meminfo').read_text().splitlines())
        available = int(mem['MemAvailable'].split()[0])*1024
        psi = dict(s.split('=') for s in Path('/proc/pressure/memory').read_text().splitlines()[1].split()[1:])
        memory_events=dict(row.split() for row in (self.cg/'memory.events').read_text().splitlines())
        cpu=dict(row.split() for row in (self.cg/'cpu.stat').read_text().splitlines())
        sample = {'available_mib':available//2**20,'disk_free_mib':shutil.disk_usage(self.root).free//2**20,
                'memory_full_avg10':float(psi['avg10']), 'swap_free_mib':int(mem['SwapFree'].split()[0])//1024,
                'scope_memory_mib':int((self.cg/'memory.current').read_text())//2**20,
                'scope_cpu_usec':int(cpu['usage_usec']), 'scope_oom_kills':int(memory_events['oom_kill']),
                'scope_pids':int((self.cg/'pids.current').read_text())}
        if self.scenario == 'resident':
            # Diagnostics, not substitutes for the host-wide stop. File cache is
            # a cgroup charge too; current minus anon is not "per-VM overhead".
            stat_fields=dict(row.split() for row in (self.cg/'memory.stat').read_text().splitlines())
            for name in ('anon','file','kernel'):
                if name in stat_fields:
                    sample['scope_'+name+'_mib']=int(stat_fields[name])//2**20
            # Host-wide page counts, not attribution to the test or to a particular application.
            for row in Path('/proc/vmstat').read_text().splitlines():
                k,v=row.split()
                if k in ('pswpin','pswpout','pgscan_direct','pgscan_kswapd'):
                    sample['host_'+k+'_pages']=int(v)
            pressure=(self.cg/'memory.pressure').read_text().splitlines()
            full=next(line for line in pressure if line.startswith('full '))
            sample['scope_memory_full_avg10']=float(dict(v.split('=') for v in full.split()[1:])['avg10'])
        return sample

    # Only on failure: concurrent foreground and monitor checks must
    # publish the same source, sample and reason as one observation.
    _failure_lock = threading.Lock()

    def refuse(self, source, sample, reason):
        with self._failure_lock:
            if self.guard_failure is None:
                self.guard_reason = reason
                self.guard_failure = (source, sample)

    def admit(self):
        sample = {}
        try:
            sample = self.resources()
            return self._admit(sample)
        except Exception as exc:
            source = 'watchdog' if threading.current_thread() is self.guard else 'foreground'
            self.refuse(source, sample, exc.reason if isinstance(exc, AdmissionError)
                        else 'resource check unavailable')
            # Foreground checks can trip ahead of the two-second monitor. Skip
            # all pane/screenshot work on that path too; go straight to teardown.
            self.guard_error = str(exc)
            raise

    def _admit(self, val):
        self.note('admission', **val)
        host_reserve(val)
        if self.desktop is not None and self.desktop.poll() is not None:
            raise AdmissionError('desktop compositor probe exited or timed out')
        if self.fleet:
            limit = (self.cg/'memory.max').read_text().strip()
            if not limit.isdigit() or int(limit) > 19*GIB:
                raise AdmissionError('fleet requires dedicated scope with MemoryMax<=19G')
            if (self.cg/'memory.swap.max').read_text().strip() != '0':
                raise AdmissionError('fleet needs MemorySwapMax=0')
            tasks=(self.cg/'pids.max').read_text().strip()
            if not tasks.isdigit() or int(tasks) > 4096:
                raise AdmissionError('fleet needs TasksMax<=4096')
            if val['scope_oom_kills']:
                raise AdmissionError('OOM kill in fleet scope')
            if int(limit)//2**20-val['scope_memory_mib'] <= 900:
                raise AdmissionError('scope reserve must exceed 900 MiB')
        return val

    def begin_guard(self):
        self.admit()
        def monitor():
            while not self.stopping.wait(2):
                try:
                    self.admit()
                except Exception as exc:
                    self.guard_error = str(exc)
                    self.note('safety-stop', reason=self.guard_error)
                    if not self.stopping.is_set():
                        os.kill(os.getpid(), signal.SIGTERM)
                    return
        self.guard = threading.Thread(target=monitor, daemon=True)
        self.guard.start()

    def cmd(self, argv, *, dest=None, cwd=None, data=None, timeout=90, expect=True, record=True):
        if self.guard_error and not self.stopping.is_set():
            raise RuntimeError(self.guard_error)
        env = dict(self.env, BAY_HOME=str(self.stores[dest or self.registry]))
        argv = list(map(str,argv))
        start = time.monotonic()
        proc = subprocess.run(argv, input=data if data is not None else '',capture_output=True,
                              env=env, cwd=cwd or self.root, timeout=timeout, text=True,errors='replace')
        if record:
            self.note('command', argv=argv, registry=dest or self.registry, rc=proc.returncode,
                      seconds=round(time.monotonic()-start,3), stderr=proc.stderr[-1200:])
        if expect:
            require(proc.returncode==0, f'{shlex.join(argv[:5])}: exit {proc.returncode}: {(proc.stderr or proc.stdout)[-1800:]}')
        return proc

    def bay(self,*args,**kw):
        return self.cmd([self.bin,*args],**kw)

    def guest(self,p,*args,**kw):
        return self.bay('exec',p,'--',*args,**kw).stdout

    def projects(self,**kw):
        return {p['id']:p for p in (json.loads(self.bay('list','--json',**kw).stdout) or [])}

    def background(self, argv, log, **env):
        with (self.evidence/log).open('x') as fp:
            return subprocess.Popen(list(map(str,argv)),cwd=self.root,env={**self.env,**env},
                                    stdin=subprocess.DEVNULL,stdout=fp,stderr=subprocess.STDOUT,start_new_session=True)

    def preflight(self):
        # KVM_GET_API_VERSION via an opened fd checks real permission, not /dev/kvm's mere existence.
        with open('/dev/kvm','rb+', buffering=0) as fp:
            require(fcntl.ioctl(fp,0xAE00)==12,'unsupported KVM API')
        for f in (self.bin, self.image, Path(self.env['BAY_MSB']), self.herd[0]):
            require(f.is_file(),f'missing artifact: {f}')
        self.bin,bay_hash=pin(self.bin,self.root/'bay',executable=True)
        self.image,self.image_hash=pin(self.image,self.root/'base.tar')
        self.note('environment', arch=os.uname().machine, kernel=os.uname().release,
                  kvm_api=12, bay_sha256=bay_hash, image_sha256=self.image_hash, herdr=self.cmd([self.herd[0],'--version']).stdout.strip())
        if self.scenario in ('conversation', 'daypilot', 'fleet'):
            self.start_model()
        self.herdr = self.background([*self.herd,'server'],'herdr.log')
        def server_ready():
            require(self.herdr.poll() is None,'private Herdr exited; see herdr.log')
            return self.sock.is_socket()
        eventually(server_ready,10,'private Herdr socket')

    def start_model(self, *, greedy=False, qwen3=None):
        model = qwen3 or FIX/'cache/qwen-verified.gguf'
        expected = '061b54daade076b5d3362dac252678d17da8c68f07560be70818cace6590cb1a' if qwen3 else QWEN
        if self.model_lock is None:
            self.model_lock = model.open('rb')
            try:
                fcntl.flock(self.model_lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError as error:
                self.model_lock.close()
                self.model_lock = None
                raise RuntimeError('another lab owns the local model fixture') from error
        require(digest(model)==expected,'unexpected GGUF digest')
        self.note('verified-model',sha256=expected)
        with socket.socket() as sock:
            sock.bind(('127.0.0.1',0)); self.port = sock.getsockname()[1]
        llama = FIX/'llama'
        # Keep historical fleet settings unchanged. The single-project daily pilot
        # uses a smaller compute batch for the full, tool-bearing OMP prompt.
        threads, ubatch = (min(8, len(os.sched_getaffinity(0))), 128) if self.scenario == 'daypilot' or self.work_pilot else (4, 512)
        context = 8192 if qwen3 else 32768
        self.note('model-config', context=context, slots=1, threads=4, prefill_threads=threads, ubatch=ubatch)
        self.model = self.background([llama/'llama-server','--host','127.0.0.1','--port',self.port,
                                      '-m',model,'-a','qwen','-c',context,'-np','1','-t','4',
                                      '-tb',threads,'-ub',ubatch,'-ngl','0',
                                      *(['--reasoning','off'] if qwen3 else []),
                                      *(['--temp','0','--seed','1'] if greedy else [])],
                                      'model.log',LD_LIBRARY_PATH=str(llama))
        def healthy():
            require(self.model.poll() is None,'owned llama-server exited; see model.log')
            try:
                with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(f'http://127.0.0.1:{self.port}/health',timeout=1) as r:
                    return json.load(r).get('status')=='ok'
            except OSError:
                return False
        eventually(healthy,60,'local model readiness')

    def pane(self,p, attach=True):
        workspace = json.loads(self.cmd([*self.herd,'workspace','create','--cwd',self.root,
                                         '--label',p,'--no-focus']).stdout)['result']
        pane = workspace['root_pane']['pane_id']
        self.panes[pane]=p
        if attach:
            self.launch(pane,p)
        return pane

    def launch(self,pane,p):
        # The terminal inherits no caller environment. Explicitly select source/destination registry.
        argv=['env','BAY_HOME='+str(self.stores[self.registry]),self.bin,'open','--id',p]
        self.launch_time[pane] = time.monotonic()
        self.cmd([*self.herd,'pane','run',pane,'exec '+shlex.join(list(map(str,argv)))])

    def keys(self,pane,*keys):
        self.cmd([*self.herd,'pane','send-keys',pane,*keys])

    def send(self,pane,text):
        self.cmd([*self.herd,'pane','send-text',pane,text]); self.keys(pane,'Enter')

    def screen(self,pane,stage,needle,timeout=45):
        proc=self.cmd([*self.herd,'pane','wait-output',pane,'--source','visible','--match',needle,'--timeout',str(timeout*1000)],
                      timeout=timeout+5,expect=False)
        text=self.cmd([*self.herd,'pane','read',pane,'--source','visible','--format','text']).stdout
        (self.evidence/(stage+'.screen.txt')).write_text(text)
        require(proc.returncode==0 and needle in text,f'{stage}: {needle!r} not visible; see saved pane')

    def stop(self,p,dest=None):
        self.bay('stop',p,dest=dest)

    def grant(self,p):
        self.bay('policy','grant-model','--url',f'http://127.0.0.1:{self.port}/v1/chat/completions',
                 '--model','qwen','--ttl','4h' if self.fleet else '30m',p,'local')

    def failure_screens(self):
        if self.guard_error or not self.sock.is_socket():
            return
        for pane,p in self.panes.items():
            shot = self.cmd([*self.herd,'pane','read',pane,'--source','recent','--lines','35','--format','text'],expect=False,timeout=5)
            if shot.returncode==0:
                (self.evidence/('failure-'+p+'-'+pane.replace(':','-')+'.screen.txt')).write_text(shot.stdout)

    def stop_guard(self):
        self.stopping.set()
        if self.guard:
            self.guard.join(timeout=3)
            if self.guard.is_alive():
                self.guard_error = 'resource monitor still running'
                return False
        return True

    def verify_guard(self):
        require(self.guard_failure is None and not self.guard_error, self.guard_error or 'resource admission failed')

    def close(self):
        errors=[]
        if not self.stop_guard():
            errors.append('resource monitor still running')
        for dest in ('s','d'):
            if not self.stores[dest].is_dir():
                continue
            try:
                records = self.projects(dest=dest)
                for p, state in records.items():
                    require(p.startswith(self.prefix+'-'), 'unexpected ID in private registry; refusing cleanup')
                    if state['phase'] not in ('stopped','retired','failed'):
                        try:
                            self.stop(p,dest)
                        except Exception as e:
                            errors.append(f'{dest}/{p}: {e}')
                census=json.loads(self.bay('doctor',dest=dest).stdout)
                self.note('shutdown-census',registry=dest,states=census['backend'])
                require(all(st=='stopped' for st in (census['backend'] or {}).values()),'backend still has non-stopped VM')
            except Exception as e:
                errors.append(str(e))
        try:
            if self.herdr and self.herdr.poll() is None and self.sock.is_socket():
                result = self.cmd([*self.herd,'server','stop'],expect=False,timeout=5)
                if result.returncode:
                    errors.append('Herdr graceful stop refused')
        except (OSError, RuntimeError, subprocess.SubprocessError) as exc:
            errors.append('Herdr shutdown: ' + type(exc).__name__)
        finally:
            for child in (self.herdr,self.model,self.desktop):
                if child is None or child.poll() is not None:
                    continue
                try:
                    child.terminate()
                    try:
                        child.wait(5)
                    except subprocess.TimeoutExpired:
                        child.kill()
                        child.wait(5)
                except (OSError, subprocess.SubprocessError) as exc:
                    errors.append('helper shutdown: ' + type(exc).__name__)
            if self.model_lock is not None:
                self.model_lock.close()
                self.model_lock = None
        self.note('cleanup', errors=errors)
        require(not errors, 'cleanup failed: '+'; '.join(errors))


def parallel(fn, slots, workers=2):
    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
        return list(pool.map(fn,slots))
