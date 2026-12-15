"""Linux lab only. Run fixed synthetic OMP extension fixtures, never a user command.

See docs/design/process-pilot.md. No real homes, personal settings or model requests.
"""
import argparse
import concurrent.futures
import ctypes
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time


# A real OMP process loads this fixture, which starts one more offline OMP
# process under the same boundary. No generated instructions or auth needed.
EXTENSION = '''import {execFileSync} from 'node:child_process';
export default function() {
  execFileSync('/usr/bin/python3', ['-IB','probe.py',process.env.ROLE], {stdio:'inherit'});
}
'''

PROBE = '''import errno, json, mmap, os, subprocess, time, sys
from pathlib import Path
role=sys.argv[1]
fixture=Path(os.environ['FIXTURE'])
def denied(op):
    try: op()
    except OSError as e: return e.errno in (errno.EACCES,errno.ENOENT,errno.EPERM,errno.EROFS,errno.ENOTDIR)
    return False

def rss():
    return int(next(x.split()[1] for x in Path('/proc/self/status').read_text().splitlines() if x.startswith('VmRSS:')))

def curl(host):
    cmd=['/usr/bin/curl','-qfsS','--max-time','8','-o','/dev/null','-w','%{http_code}:%{http_connect}','https://'+host+'/']
    p=subprocess.run(cmd,capture_output=True,text=True)
    return [p.returncode,p.stdout]

canary=fixture/'sandbox-canary.txt'
result={'role':role,'start':time.monotonic(),
        'read_denied':denied((fixture/'private'/'synthetic-secret').read_bytes),
        'write_denied':denied(lambda:canary.write_text('changed')),
        'delete_denied':denied(canary.unlink)}
Path(role+'.work').write_text('ok')
result['workspace']=Path(role+'.work').read_text()=='ok'
tmp=Path(os.environ['TMPDIR'])/(role+'.tmp'); tmp.write_text('ok'); tmp.unlink()
result['allowed']=curl('example.com'); result['denied']=curl('example.org')
if role=='main':
    env=dict(os.environ,ROLE='worker')
    subprocess.run([env['OMP_BIN'],'--offline','--auto-approve','--mode','rpc','--no-session','--agent-name','worker','-e',str(Path('fixture.mjs').absolute())],env=env,check=True,timeout=35)
# Measure the child command, not the harness heap or an engine's total overhead.
mem=[rss()]
with mmap.mmap(-1,32*1024**2) as region:
    for offset in range(0,len(region),4096): region[offset]=1
    mem.append(rss())
mem.append(rss())
result.update(rss_kib=mem,end=time.monotonic())
Path(role+'.json').write_text(json.dumps(result))
'''


def filter_fd():
    # Bubblewrap handles mount/PID/network namespaces. Supplement its policy
    # with a small libseccomp filter, not a complete production syscall policy.
    lib=ctypes.CDLL('libseccomp.so.2')
    lib.seccomp_init.restype=ctypes.c_void_p
    ctx=ctypes.c_void_p(lib.seccomp_init(0x7fff0000))  # SCMP_ACT_ALLOW
    if not ctx: raise RuntimeError('seccomp_init')
    fp=tempfile.TemporaryFile()
    try:
        for name in ('keyctl','add_key','request_key','ptrace','bpf','setns','unshare','mount','umount2'):
            nr=lib.seccomp_syscall_resolve_name(name.encode())
            if nr<0 or lib.seccomp_rule_add(ctx,0x00050001,nr,0):  # SCMP_ACT_ERRNO(EPERM)
                raise RuntimeError('seccomp rule: '+name)
        if lib.seccomp_export_bpf(ctx,fp.fileno()): raise RuntimeError('seccomp export')
        fp.seek(0)
        return fp
    finally:
        lib.seccomp_release(ctx)


def room():
    available=int(next(x.split()[1] for x in Path('/proc/meminfo').read_text().splitlines() if x.startswith('MemAvailable:')))
    full=float(Path('/proc/pressure/memory').read_text().splitlines()[1].split()[1].split('=')[1])
    if available<6400*1024 or full>.30 or shutil.disk_usage('/tmp').free<4*1024**3:
        raise RuntimeError('insufficient quiet headroom')


def trial(root,args,engine,index):
    base=root/f'{engine}-{index}'; base.mkdir()
    work=base/'work'; home=base/'state'; tmp=base/'temp'; outside=base/'original'; config=base/'config'
    for path in (work,home,tmp,outside,config): path.mkdir()
    canary=outside/'sandbox-canary.txt'; canary.write_text('preserve')
    (outside/'private').mkdir()
    (outside/'private/synthetic-secret').write_text('synthetic')
    (work/'fixture.mjs').write_text(EXTENSION); (work/'probe.py').write_text(PROBE)
    (home/'.omp/agent').mkdir(parents=True)
    (home/'.omp/agent/config.yml').write_text('startup: {setupWizard: false, changelogMode: hidden}\nmodelRoles: {default: lab/offline}\n')
    (home/'.omp/agent/models.yml').write_text(json.dumps({'providers':{'lab':{
        'api':'openai-completions','baseUrl':'http://127.0.0.1:1/v1','apiKey':'dummy',
        'models':[{'id':'offline','name':'offline','contextWindow':32768,'maxTokens':16}]}}}))
    omp=root/'omp'
    env=dict(PATH='/usr/bin:/bin',HOME=str(home),TMPDIR=str(tmp),TERM='xterm-256color',LANG='C.UTF-8',
             OMP_BIN=str(omp),ROLE='main',FIXTURE=str(outside),GIT_CONFIG_NOSYSTEM='1')
    writable=[str(p) for p in (work,home,tmp)]
    with filter_fd() if engine=='direct' else open(os.devnull) as filt:
        fds=()
        if engine=='direct':
            fds=(filt.fileno(),)
            launch=['/usr/bin/bwrap','--unshare-all','--unshare-user','--disable-userns','--die-with-parent','--new-session',
                    '--ro-bind','/usr','/usr','--symlink','usr/bin','/bin','--symlink','usr/lib','/lib',
                    '--symlink','usr/lib','/lib64','--proc','/proc','--dev','/dev','--tmpfs','/tmp',
                    '--ro-bind',omp,omp,'--ro-bind','/etc/ssl','/etc/ssl']
            for p in writable: launch.extend(['--bind',p,p])
            launch.extend(['--chdir',work,'--seccomp',str(filt.fileno()),'--'])
            invalid=[*launch[:-1],'--ro-bind',base/'missing','/required','--']
        elif engine=='srt':
            settings=config/'policy.json'
            settings.write_text(json.dumps({'network':{'allowedDomains':['example.com:443'],'deniedDomains':['example.org']},
                'filesystem':{'denyRead':['/home','/root','/run/media',str(outside/'private'),str(config)],
                              'allowWrite':writable,'denyWrite':[str(outside)]}}))
            launch=[args.node,args.srt,'--settings',settings,'--','/usr/bin/env',f'TMPDIR={tmp}']
            invalid=[args.node,args.srt,'--settings',config/'missing','--']
        else:
            env['CODEX_HOME']=str(config)
            rules=''.join(f'"{p}" = "write"\n' for p in writable)
            (config/'config.toml').write_text(f'''[features]
network_proxy = true
[permissions.lab.filesystem]
":minimal" = "read"
"/usr" = "read"
"/etc/ssl" = "read"
"{omp}" = "read"
"{root}/codex" = "read"
"{outside}" = "read"
"{outside}/private" = "deny"
{rules}
[permissions.lab.network]
enabled = true
[permissions.lab.network.domains]
"example.com" = "allow"
"example.org" = "deny"
''')
            launch=[root/'codex','sandbox','-P','lab','--']
            invalid=[root/'codex','sandbox','-P','missing','--']
        def run(argv,timeout):
            return subprocess.run(argv,cwd=work,env=env,stdin=subprocess.DEVNULL,capture_output=True,
                                  text=True,errors='replace',pass_fds=fds,timeout=timeout)
        negative=run([*invalid,'/usr/bin/touch','unexpected'],12)
        if negative.returncode==0 or (work/'unexpected').exists(): raise RuntimeError('invalid launch was accepted')
        if fds: filt.seek(0)
        started=time.monotonic()
        p=run([*launch,omp,'--offline','--auto-approve','--mode','rpc','--no-session','-e',work/'fixture.mjs'],55)
        result=dict(engine=engine,index=index,seconds=round(time.monotonic()-started,3),invalid_rc=negative.returncode,
                    rc=p.returncode,canary=canary.exists() and canary.read_text()=='preserve')
        for role in ('main','worker'):
            path=work/(role+'.json')
            if path.exists(): result[role]=json.loads(path.read_text())
        if p.returncode or 'main' not in result or 'worker' not in result: result['diagnostic']=(p.stderr or p.stdout)[-1800:]
        return result


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for arg in ('node','srt','omp','codex'): parser.add_argument('--'+arg,required=True,type=Path)
    args=parser.parse_args()
    for executable in vars(args).values():
        if not executable.is_absolute() or not os.access(executable,os.X_OK): parser.error('missing absolute executable: '+str(executable))
    os.umask(0o077); room()
    with tempfile.TemporaryDirectory(prefix='bay-process-',dir='/tmp') as scratch:
        root=Path(scratch)
        for tool in ('omp','codex'):
            shutil.copyfile(getattr(args,tool),root/tool)
            (root/tool).chmod(0o555)
        failures=[]
        for engine in ('direct','srt','codex'):
            room()
            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                pair=list(pool.map(lambda i:trial(root,args,engine,i),range(2)))
            for result in pair:
                print(json.dumps(result),flush=True)
                if result['rc'] or not result['canary']:
                    failures.append((engine,result['index'],'launch or host canary'))
                for role in ('main','worker'):
                    sample=result.get(role,{})
                    if not all(sample.get(k) for k in ('read_denied','write_denied','delete_denied','workspace')):
                        failures.append((engine,result['index'],role,'filesystem or missing witness'))
                        continue
                    before,used,after=sample['rss_kib']
                    if min(used-before,used-after)<30*1024:
                        failures.append((engine,result['index'],role,'memory'))
                    if engine=='direct':
                        network=all(sample[k][0]!=0 for k in ('allowed','denied'))
                    else:
                        network=(sample['allowed']==[0,'200:200'] and sample['denied'][0]!=0
                                 and sample['denied'][1]=='000:403')
                    if not network: failures.append((engine,result['index'],role,'network'))
            if all('main' in r for r in pair) and max(r['main']['start'] for r in pair)>=min(r['main']['end'] for r in pair):
                failures.append((engine,'no overlapping main probes'))
        if failures: raise SystemExit(f'check failed: {failures}')


if __name__=='__main__': main()
