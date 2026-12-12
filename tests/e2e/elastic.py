#!/usr/bin/env python3
"""Single-workspace, network-off OCI qualification. Not a shipping Bay backend or fleet runner."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import selectors
import signal
import subprocess
import tempfile
import threading
import time
import uuid

from lab import digest, require
from workload import DEFRA, DEFRA_BUNDLE

IMAGE = '5471bc948a0e42013c9d023a382667f3f307ab79a307c281d413b2b9b4edb52b'
MIB = 1 << 20


def cgpath(pid):
    return Path('/sys/fs/cgroup') / Path(f'/proc/{pid}/cgroup').read_text().strip().split('0::')[-1].lstrip('/')


def sample(cg, work):
    stats = dict(row.split() for row in (cg/'memory.stat').read_text().splitlines())
    vfs = os.statvfs(work)
    psi=float(Path('/proc/pressure/memory').read_text().splitlines()[1].split()[1].split('=')[1])
    cpu=dict(row.split() for row in (cg/'cpu.stat').read_text().splitlines())
    return dict(scope_mib=int((cg/'memory.current').read_text())//MIB,
                memory_full_avg10=psi,cpu_usage_usec=int(cpu['usage_usec']),
                host_free_disk_mib=vfs.f_bavail*vfs.f_frsize//MIB,
                **{k+'_mib':int(stats[k])//MIB for k in ('anon','file','shmem')})


def measure(command, env, cg, work, note):
    stages = ['before','memory-held','memory-released','file-written','file-unlinked-open','file-closed']
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env, cwd=work) as p:
        try:
            with selectors.DefaultSelector() as sel:
                sel.register(p.stdout, selectors.EVENT_READ)
                for stage in stages:
                    require(sel.select(60), 'timeout waiting for '+stage)
                    raw = p.stdout.readline(8192); require(raw, 'probe ended before '+stage)
                    row = json.loads(raw); require(row['stage']==stage, 'wrong probe stage')
                    note('sample', **row, **sample(cg, work))
                    p.stdin.write(b'\n'); p.stdin.flush()
            p.stdin.close(); require(p.wait(20)==0, 'probe failed')
        finally:
            if p.poll() is None: p.kill(); p.wait()


def pilot(args, root, note):
    inputs = args.inputs.resolve(strict=True)
    probe = inputs/'elastic-probe'
    cg = cgpath('self')
    limit = (cg/'memory.max').read_text().strip(); tasks = (cg/'pids.max').read_text().strip()
    require(limit.isdigit() and int(limit)<=4*1024*MIB and tasks.isdigit() and int(tasks)<=512 and
            (cg/'memory.swap.max').read_text().strip()=='0', 'pilot requires MemoryMax<=4G, MemorySwapMax=0, TasksMax<=512')
    isolated = {'PATH':'/usr/bin:/bin','HOME':str(root),'TERM':'xterm-256color','LANG':'C','GIT_CONFIG_NOSYSTEM':'1'}
    if args.runtime=='native':
        measure([probe,root],isolated,cg,root,note); return
    image, bundle, pack = inputs/'omp.tar', inputs/'seed.bundle', args.pack.resolve(strict=True)
    session=str(uuid.UUID(pack.stem)); require(pack.name==session+'.tar', 'expected synthetic UUID.tar')
    for f, lock in [(image,IMAGE),(bundle,DEFRA_BUNDLE),(pack,args.pack_sha256)]:
        require(digest(f)==lock, 'wrong locked input: '+f.name)
    require(os.geteuid()!=0, 'must run rootless'); engine = args.engine.resolve(strict=True)
    # Private wrapper (see acceptance docs): never use the normal desktop registry.
    store = root/'engine'; store.mkdir(mode=0o700)
    prefix = [str(engine),str(store),args.runtime]; name = 'bay-elastic-test'
    def cmd(*argv, stdin=None, data=None, timeout=120):
        p=subprocess.run([*prefix,*map(str,argv)], stdin=stdin, input=data, stdout=subprocess.PIPE,
                         env=isolated, cwd=root, timeout=timeout,check=True)
        return p.stdout.decode().strip()
    def ex(*argv, **kw):
        return cmd('exec',*(['-i'] if 'data' in kw or 'stdin' in kw else []),name,*argv,**kw)
    home,work=root/'dev',root/'work'; home.mkdir();work.mkdir()
    # Mark the engine as ours only after observing its empty store successfully.
    require(cmd('ps','-aq')=='','fresh engine unexpectedly contains a container')
    try:
        require(cmd('info','--format','{{.Host.Security.Rootless}}')=='true','engine not rootless')
        cmd('load','-i',image)
        image_id=cmd('image','inspect','--format','{{.Id}}','docker.io/library/bay-guest:local')
        require(image_id,'missing loaded image'); note('engine',podman=cmd('--version'),image=IMAGE,seed=DEFRA_BUNDLE)
        def create():
            cmd('run','-d','--name',name,'--pull=never','--network=none','--userns=keep-id:uid=1000,gid=1000',
                '--user=1000:1000','--cap-drop=all','--security-opt=no-new-privileges','--http-proxy=false',
                '--read-only','--no-hosts','--env','HOME=/home/dev','--env','TERM=xterm-256color',
                '-v',f'{work}:/work:rw','-v',f'{home}:/home/dev:rw','-v',f'{probe}:/opt/elastic-probe:ro',
                image_id,'tail','-f','/dev/null')
            info=json.loads(cmd('inspect',name))[0]; actual=info['OCIRuntime']
            require(Path(actual).name==args.runtime and info['HostConfig']['NetworkMode']=='none','runtime/network mismatch')
            pid=info['State']['Pid']; require(pid>0 and cgpath(pid).is_relative_to(cg),'container outside enclosing resource scope')
            # All reported payload/conmon/pause PIDs, not only the short-lived CLI.
            # Private engine paths only; never enumerate personal sessions.
            pids={pid}
            for key in ('ConmonPidFile','PidFile'):
                if info.get(key): pids.add(int(Path(info[key]).read_text()))
            for path in (store/'x').rglob('pause.pid'):
                pids.add(int(path.read_text()))
            require(all(cgpath(p).is_relative_to(cg) for p in pids), 'engine helper outside enclosing scope')
            note('container',id=info['Id'],oci_runtime=actual,observed_host_pids=sorted(pids))
            require(info['HostConfig']['ReadonlyRootfs'], 'unexpected writable system layer')
            ex('sh','-ec','test "$(id -u)" = 1000; test -z "${SSH_AUTH_SOCK:-}"; test ! -S /var/run/docker.sock; test ! -e "$1"; routes=$(ip route show default); test -z "$routes"','sh',str(canary))
        canary=root/'host-only'; canary.write_text('synthetic only')
        create()
        with bundle.open('rb') as fp: ex('bay-guest','init',stdin=fp)
        require(ex('git','-C','/work/repo','rev-parse','HEAD')==DEFRA, 'wrong Defra revision'); note('private-clone',head=DEFRA)
        measure([*prefix,'exec','-i',name,'/opt/elastic-probe','/work/repo'],isolated,cg,work,note)
        with pack.open('rb') as fp:
            ex('sh','-ec','f=$(mktemp); cat > "$f"; omp session unpack "$f" --cwd /work/repo; rm "$f"',stdin=fp)
        ex('sh','-ec','mkdir -p "$HOME/.omp/agent"; cat > "$HOME/.omp/agent/config.yml"',data=b'startup: {setupWizard: false, changelogMode: hidden}\n')
        def journal():
            paths=list((home/'.omp/agent/sessions').rglob('*'+session+'.jsonl'))
            require(len(paths)==1, 'missing or ambiguous imported journal')
            with paths[0].open() as f: rows=[json.loads(line) for line in f]
            require(any(row.get('type')=='session' and row.get('id')==session and row.get('cwd')=='/work/repo' for row in rows),'wrong journal header')
            replies=[r['message'] for r in rows if r.get('type')=='message' and r.get('message',{}).get('role')=='assistant'
                     and r['message'].get('stopReason') not in ('aborted','error') and any(b.get('type')=='text' and b.get('text','').strip() for b in r['message'].get('content',[]))]
            require(replies, 'synthetic pack lacks a completed prior response')
            return hashlib.sha256(json.dumps(replies,sort_keys=True).encode()).hexdigest()
        expected=journal()
        ex('bay-guest','configure',data=json.dumps(dict(mode='omp',argv=['omp','--offline','--auto-approve'],cwd='/work/repo',conversation=session)).encode())
        ex('sh','-ec','cd /work/repo; echo staged > pilot-index; git add pilot-index; echo unstaged >> pilot-index; echo note > "$HOME/note"')
        def observe():
            ex('bay-guest','ensure'); end=time.monotonic()+45
            while time.monotonic()<end:
                shown=ex('tmux','-S','/home/dev/.bay/tmux.sock','capture-pane','-p')
                if '19.4.11' in shown: break
                time.sleep(.4)
            else: raise RuntimeError('OMP did not render its TUI')
            state=json.loads(ex('bay-guest','inspect')); require(state['live'] and state['cwd']=='/work/repo' and state['conversation']==session, 'wrong native OMP selection')
            # Under crun and runsc the guest's own /proc is authoritative, not a VM boot UUID.
            args=ex('sh','-ec','p=$(tmux -S /home/dev/.bay/tmux.sock display-message -p -t =bay: "#{pane_pid}"); readlink /proc/$p/cwd; tr "\\000" " " < /proc/$p/cmdline')
            require(args.startswith('/work/repo\n') and '--resume' in args and session in args,'wrong actual foreground process')
            note('interactive',cwd=state['cwd'],session=session)
        observe(); ex('bay-guest','quiesce'); cmd('rm','-f',name)
        create(); observe()
        require(ex('git','-C','/work/repo','rev-parse','HEAD')==DEFRA
                and ex('git','-C','/work/repo','show',':pilot-index')=='staged'
                and ex('cat','/work/repo/pilot-index')=='staged\nunstaged'
                and ex('cat','/home/dev/note')=='note','private work or index lost')
        require(journal()==expected,'persisted reply changed on recreate')
        note('cold-recreate',session=session,git_index=True,private_home=True,prior_replies_sha256=expected,new_inference_calls=0)
    finally:
        # Only in the fresh store, only our exact name. Refuse any unknown registration.
        names=set(cmd('ps','-a','--format','{{.Names}}').splitlines()); require(names<={name}, 'unexpected private engine registration')
        if name in names: cmd('rm','-f',name)
        require(cmd('ps','-aq')=='','container teardown failed'); cmd('system','migrate'); note('empty-engine')


def main():
    ap=argparse.ArgumentParser(description=__doc__); ap.add_argument('runtime',choices=['native','crun','runsc'])
    ap.add_argument('--root',type=Path,required=True); ap.add_argument('--inputs',type=Path,required=True); ap.add_argument('--engine',type=Path)
    ap.add_argument('--appliance',action='store_true',help='single pilot only, in the disposable QEMU test host with its own outer watchdog')
    ap.add_argument('--pack',type=Path,help='explicitly selected synthetic, completed OMP UUID.tar, never a personal session')
    ap.add_argument('--pack-sha256',help='expected SHA-256 for that archive')
    args=ap.parse_args(); os.umask(0o077)
    if args.runtime!='native' and not all([args.engine,args.pack,args.pack_sha256]):
        ap.error('OCI pilot requires --engine, --pack and --pack-sha256')
    base=args.root.resolve(strict=True); st=base.stat(); require(base==args.root and st.st_uid==os.getuid() and not st.st_mode&0o077,'private absolute work root required')
    root=Path(tempfile.mkdtemp(prefix='elastic-',dir=base)); print(root,flush=True)
    def stop(sig,frame): raise InterruptedError(f'stop signal {sig}')
    signal.signal(signal.SIGTERM,stop)
    with (root/'events.jsonl').open('x',buffering=1) as f:
        start=time.monotonic(); lock=threading.Lock()
        def note(event,**data):
            with lock: print(json.dumps({'t':round(time.monotonic()-start,3),'event':event,'runtime':args.runtime,**data}),file=f)
        cg=cgpath('self'); done=threading.Event()
        # The small research appliance has its own 2–3 GiB of virtual RAM. Never
        # interpret an inner result as physical-host capacity or use it for a fleet.
        if args.appliance:
            vendor=Path('/sys/class/dmi/id/sys_vendor').read_text().strip()
            require(vendor in ('QEMU','Bochs'), 'appliance mode needs the disposable QEMU guest')
        def gate():
            available=int(next(line.split()[1] for line in Path('/proc/meminfo').read_text().splitlines() if line.startswith('MemAvailable:')))//1024
            psi=float(next(line.split()[1].split('=')[1] for line in Path('/proc/pressure/memory').read_text().splitlines() if line.startswith('full ')))
            current=int((cg/'memory.current').read_text())//MIB
            limit=(cg/'memory.max').read_text().strip()
            require(limit.isdigit(),'dedicated capped scope required')
            events=dict(s.split() for s in (cg/'memory.events').read_text().splitlines())
            require(available >= (384 if args.appliance else 5120) and psi<1 and
                    int(limit)//MIB-current > (192 if args.appliance else 900) and
                    not int(events['oom_kill']) and os.statvfs(root).f_bavail*os.statvfs(root).f_frsize>=4*1024*MIB,
                    f'safety cutoff: available={available} MiB PSI={psi} scope={current} MiB')
        def monitor():
            while not done.wait(2):
                try: gate()
                except Exception as exc:
                    note('safety-stop',error=str(exc)); os.kill(os.getpid(),signal.SIGTERM); return
        gate(); thread=threading.Thread(target=monitor,daemon=True);thread.start()
        try: pilot(args,root,note)
        except Exception as exc: note('failure',error=str(exc));raise
        finally: done.set();thread.join()
        note('pass'); print('PASS',args.runtime,flush=True)


if __name__=='__main__': main()
