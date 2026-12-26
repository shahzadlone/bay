#!/usr/bin/env python3
"""Execute one isolated *real* Bay acceptance protocol. See docs/acceptance.md."""
import argparse
import json
import os
from pathlib import Path
import secrets
import signal
import subprocess
import time
import http.server
import threading
import urllib.request
import sys

import daypilot
from lab import BAY, BUILD, Lab, eventually, parallel, require
from workload import CWD, DEFRA, configure_model, decoy_attachment, enroll, histories, live, mutate, prepare, publish, setup_model, skill, snapshot, turn, verify_blobs
from resume_fleet import accept_store, arm, gentle_gate, prior_inputs


def tmux(l,p,*args):
    return l.guest(p,'tmux','-S','/home/dev/.bay/tmux.sock',*args)


def clients(l,p,count):
    result=l.bay('exec',p,'--','tmux','-S','/home/dev/.bay/tmux.sock','list-clients','-F','#{session_id} #{client_tty}',expect=False,record=False)
    lines=result.stdout.strip().splitlines()
    return result.returncode==0 and len(lines)==count and len({x.split()[0] for x in lines})==1 and len(set(lines))==count


def neg(l,proc,target):
    require(proc.returncode!=0,target+' unexpectedly succeeded'); require(proc.stderr.strip() or proc.stdout.strip(),target+' failed without diagnostic')
    l.note('negative',target=target,rc=proc.returncode,diagnostic=(proc.stderr or proc.stdout).strip()[-450:])


def profiles(l,v1):
    a,b,c=(l.prefix+'-'+s for s in 'abc')
    for p in (a,b,c): enroll(l,p,v1 if p==b else '@stable','shell','off')
    neg(l,enroll(l,a,'@stable','shell','off',expect=False),'duplicate enrollment')
    panes=[l.pane(a,False),l.pane(a,False)]
    parallel(lambda x:l.launch(x,a),panes)
    eventually(lambda:clients(l,a,2),55,'two clients sharing one real terminal')
    mux=tmux(l,a,'list-panes','-a','-F','#{session_id} #{pane_id} #{pane_pid}').splitlines()
    require(len(mux)==1,'simultaneous opens created duplicate terminal'); l.note('duplicate-open',terminal=mux[0],panes=panes)
    l.send(panes[0],'vim fixture.txt'); l.screen(panes[1],'herdr-vim-before','BAY-VIM-FILE'); l.keys(panes[0],',','v'); l.screen(panes[1],'herdr-vim-after','MAPPED-V1')
    l.keys(panes[0],'Escape'); l.send(panes[0],':wq'); eventually(lambda:l.guest(a,'cat',CWD+'/fixture.txt').strip()=='MAPPED-V1',8,'Vim saved mapped text')
    l.send(panes[0],'mkdir -p deeper && cd deeper && pwd'); l.screen(panes[1],'herdr-shell-moved',CWD+'/deeper')
    skill(l,a,1)
    sibling='/home/dev/isolation-'+secrets.token_hex(4)
    l.guest(b,'sh','-ec','printf sibling > "$1"; test -s "$1"','sh',sibling)
    l.guest(a,'sh','-ec','''test "$(id -u)" = 1000; test "$HOME" = /home/dev; test ! -e "$1"; test ! -e "$2";
        test -z "${SSH_AUTH_SOCK:-}"; test ! -S /var/run/docker.sock; test ! -S /run/containerd/containerd.sock;
        test "$(git rev-parse HEAD)" = "$3"''','sh',l.canary,sibling,l.revision)
    off_witness(l,a)
    l.note('off-isolation',project=a,controls=['uid','host marker','sibling marker','SSH_AUTH_SOCK','management sockets','host HTTP canary','git HEAD'])
    l.guest(c,'sh','-ec','rm "$HOME/.vimrc"; printf "PRIVATE-DRIFT\\n" > "$HOME/.vimrc"')
    l.guest(a,'sh','-ec','printf private > "$HOME/.inputrc"')
    v2=publish(l,2); require(v2!=v1,'changed reviewed profile unexpectedly has same digest')
    l.bay('profile-refresh',a)
    require(l.projects()[a]['applied']==v1 and 'MAPPED-V1' in l.guest(a,'cat','/home/dev/.vimrc'),'running follower mutated')
    again=l.pane(a); eventually(lambda:clients(l,a,3),12,'third live reattach')
    require(tmux(l,a,'list-panes','-a','-F','#{session_id} #{pane_id} #{pane_pid}').splitlines()==mux,'live shell replaced')
    for p in (a,b,c): l.stop(p)
    l.bay('start',a); l.bay('start',b)
    coldpane=l.pane(a,False)
    import shlex
    cmd='cd '+shlex.quote(str(l.root/'folders'/a/'nested'))+' && exec '+shlex.quote(str(l.bin))
    l.cmd([*l.herd,'pane','run',coldpane,cmd])
    eventually(lambda:clients(l,a,1),45,'folder-bound cold shell')
    l.send(coldpane,'pwd'); l.screen(coldpane,'herdr-cold-actual-cwd',CWD+'/deeper')
    projects=l.projects(); require(projects[a]['applied']==v2 and projects[b]['applied']==v1,'cold follow/pin mismatch')
    for p,n in [(a,2),(b,1)]:
        require(f'MAPPED-V{n}' in l.guest(p,'cat','/home/dev/.vimrc'),'managed Vim version mismatch'); skill(l,p,n)
    refused=l.bay('start',c,expect=False); neg(l,refused,'drifted managed link')
    local=l.bay('exec','--no-refresh',c,'--','cat','/home/dev/.vimrc').stdout
    require(local.strip()=='PRIVATE-DRIFT' and l.projects()[c]['applied']==v1,'drifted bytes or profile lock overwritten')
    fenced=l.bay('open','--id',c,expect=False,timeout=10); neg(l,fenced,'normal attach during maintenance')
    require('repair mode' in (fenced.stderr+fenced.stdout).lower(),'open refused for a reason other than repair mode')
    require(l.bay('exec','--no-refresh',c,'--','cat','/home/dev/.vimrc').stdout==local,'normal open modified drifted bytes')
    l.bay('profile-set',a,v1); l.stop(a); l.bay('start',a)
    require(l.projects()[a]['applied']==v1 and l.guest(a,'cat','/home/dev/.inputrc')=='private','rollback replaced private seed or missed old lock')
    require(l.guest(a,'cat',CWD+'/fixture.txt').strip()=='MAPPED-V1','rollback lost uncommitted work'); skill(l,a,1)
    # A stopped project is no excuse for --no-refresh to grant network or write host state.
    for p in (a,b,c): l.stop(p)
    unsafe=l.curated/'escape'; unsafe.symlink_to(l.canary)
    manifest=l.curated/'unsafe.json'; manifest.write_text(json.dumps({'version':1,'files':[{'from':unsafe.name,'to':'.inputrc','mode':'managed'}]}))
    neg(l,l.bay('profile','diff','--channel','stable',manifest,expect=False),'unreviewed symlink source')
    unsafe.unlink(); unsafe.write_text('api_key=synthetic-acceptance-marker\n')
    blocked=l.bay('profile','diff','--channel','stable',manifest,expect=False)
    neg(l,blocked,'synthetic credential in profile')
    require('synthetic-acceptance-marker' not in blocked.stdout+blocked.stderr,'blocked credential echoed')
    l.note('profile-acceptance',follow=a,pin=b,drift=c,v1=v1,v2=v2)


def relocate(l, ids):
    # Explicit owner handoff, not a copy runnable on both registries. Only key/archive crosses.
    require(not (l.root/'d').exists(),'destination already exists'); require(not l.projects(dest='d'),'destination not empty')
    owner=l.bay('owner',dest='d').stdout.strip(); require(owner,'missing destination owner')
    key=l.root/'key'; key.write_bytes(os.urandom(32)); wrong=l.root/'wrong'; wrong.write_bytes(os.urandom(32))
    for p in ids:
        archive=l.root/(p+'.bay'); l.bay('move','--to',owner,'--key',key,'--out',archive,p,timeout=300)
        require(l.projects()[p]['phase']=='retired','source was not retired'); neg(l,l.bay('start',p,expect=False),'retired source start')
        if p==ids[0]:
            neg(l,l.bay('import','--key',wrong,archive,dest='d',expect=False,timeout=90),'wrong archive key')
            require(p not in l.projects(dest='d'),'failed decryption installed a project')
        l.note('portable-export',project=p,archive_bytes=archive.stat().st_size)
    backend=json.loads(l.bay('doctor').stdout)['backend']
    require(all(st=='stopped' for st in (backend or {}).values()),'source still has a live writer')
    l.note('sealed-source-census',states=backend)
    # Make accidental reads of the original source paths fail even on this same-physical-host run.
    for f in (l.stores['s'],l.curated,l.bundle,l.curated.parent/'seed'):
        f.rename(f.with_name('sealed-'+f.name))
    l.registry='d'
    for p in ids:
        archive=l.root/(p+'.bay'); l.bay('import','--key',key,archive,timeout=300)
        q=l.projects()[p]; require(q['phase']=='stopped' and q['network']=='off','destination not cold/off')
        require(json.loads(l.bay('policy','list',p).stdout)==[],'destination inherited a service grant')
        archive.unlink()


def off_witness(l,p):
    token=secrets.token_hex(12); hits=[]
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            hits.append(self.path); self.send_response(200); self.end_headers(); self.wfile.write(token.encode())
        def log_message(self,*args): pass
    with http.server.HTTPServer(('127.0.0.1',0),Handler) as server:
        thread=threading.Thread(target=server.serve_forever, daemon=True); thread.start()
        try:
            port=server.server_port
            with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(f'http://127.0.0.1:{port}/positive',timeout=2) as res:
                require(res.read()==token.encode(),'host canary failed positive control')
            # --no-net installs deny-all rules, but native MSB still presents a NIC and default gateway.
            routes=l.guest(p,'ip','route','show')
            gateway=next((r.split()[2] for r in routes.splitlines() if r.startswith('default via ')),None)
            require(gateway,'guest default gateway not available for discriminating witness')
            attempt=l.bay('exec',p,'--','wget','-T','2','-O','-',f'http://{gateway}:{port}/guest',expect=False,timeout=10)
            require(attempt.returncode!=0 and token not in attempt.stdout and hits==['/positive'],'guest reached host HTTP witness')
            l.note('off-canary',project=p,gateway=gateway,probe_rc=attempt.returncode,observed=hits)
        finally:
            server.shutdown(); thread.join()


def denied_model(l,p,model):
    request=json.dumps({'model':model,'messages':[{'role':'user','content':'fixture'}]})
    proc=l.bay('exec',p,'--','wget','-S','-O','/dev/null','-T','4','--header','Content-Type: application/json','--post-data',request,'http://127.0.0.1:48891/local/v1/chat/completions',expect=False)
    require(proc.returncode!=0 and '403' in proc.stderr+proc.stdout,'expected an explicit broker denial, not backend unavailability')
    l.note('broker-denial',project=p,model=model,http_status=403)


def setup_conversation(l,v1):
    p=l.prefix+'-omp'; enroll(l,p,v1,'omp','balanced'); setup_model(l,p); mutate(l,p); skill(l,p,1)
    denied_model(l,p,'not-granted')
    return p


def cold_roundtrip(l,p,sid,reopen):
    w=live(l,p); decoy,blobs=decoy_attachment(l,p); require(sid!=decoy,'second conversation reused id')
    original=snapshot(l,p); l.stop(p)
    q=l.projects()[p]; require(q['phase']=='stopped' and q['conversation']==sid,'stop did not save expected conversation')
    if l.recovery_out:
        from recovery import save_recovery
        save_recovery(l,p,sid)
    pane=reopen(p); turn(l,p,pane,'cold',sid); cold=live(l,p,sid); require(w['boot']!=cold['boot'],'not a cold reboot')
    require(snapshot(l,p)==original,'cold open changed Git state, local data, link or tool versions')
    return cold,decoy,blobs,original


def daily(l,v1,picker):
    p=setup_conversation(l,v1)
    if l.recovery_out:
        from recovery import seed_notes
        seed_notes(l,p)
    require(l.guest(p,'git','rev-parse','HEAD^').strip()==DEFRA,'guest checkout lacks pinned public Defra parent')
    require(l.projects()[p]['applied']==v1,'guest did not apply reviewed profile')
    entry=daypilot.create_map(l,picker,p)
    pane=daypilot.folder_open(l,p)
    sid=turn(l,p,pane,'folder',None)
    daypilot.editor(l,p,pane)
    cold,decoy,blobs,state=cold_roundtrip(l,p,sid,lambda project:daypilot.picker_open(l,project,picker,entry))
    verify_blobs(l,p,decoy,blobs)
    require(l.guest(p,'head','-n1','/work/repo/README.md').strip()=='MAPPED-V1','picker open lost saved public README edit')
    l.note('daypilot',project=p,entry=entry,id=sid,decoy=decoy,profile=v1,revision=l.revision,working_tree=state,**cold)
    l.stop(p)


def conversation(l,v1):
    p=setup_conversation(l,v1); sid=turn(l,p,l.pane(p),'fresh')
    cold,decoy,blobs,original=cold_roundtrip(l,p,sid,l.pane)
    l.stop(p); relocate(l,[p]); q=l.projects()[p]
    require(q['conversation']==sid and q['applied']==v1 and q['revision']==l.revision,'restored wrong conversation/profile/base')
    pane=l.pane(p); restored=eventually(lambda:live(l,p,sid),60,'offline restored exact process/cwd')
    require(restored['boot']!=cold['boot'],'relocation retained prior kernel'); l.screen(pane,'restored-agent-ready','qwen')
    require(snapshot(l,p)==original,'relocation changed Git state, local data, link or tool versions')
    verify_blobs(l,p,decoy,blobs); require(sid in histories(l,p),'primary transcript missing after restore')
    off_witness(l,p)
    l.guest(p,'sh','-ec','! grep -iq ":BEFB .* 0A " /proc/net/tcp')
    l.note('restored-offline',project=p,id=sid,decoy=decoy,**restored)
    l.stop(p); l.bay('set-network',p,'balanced'); l.grant(p)
    turn(l,p,l.pane(p),'relocated',sid); l.bay('policy','revoke',p,'local')
    denied_model(l,p,'qwen')
    l.stop(p)
    # A missing expected history must not select the surviving competitor or create a new conversation.
    path=histories(l,p)[sid][0]
    l.guest(p,'mv',path,path+'.withheld')
    try:
        refused=l.bay('open','--id',p,expect=False,timeout=15); neg(l,refused,'missing exact native history')
        require('history' in (refused.stderr+refused.stdout).lower() and live(l,p) is None,'missing session refusal not attributable to history')
    finally:
        l.guest(p,'mv',path+'.withheld',path)
        l.stop(p)


def fleet(l,v1):
    ids=[l.prefix+f'-{i:02d}' for i in range(50)]; active=ids[:25]; sessions={}
    if l.reuse:
        accept_store(l,v1); active=l.reuse['active']
    else:
        for p in ids:
            enroll(l,p,v1,'omp','balanced'); require(l.guest(p,'git','rev-parse','HEAD').strip()==l.revision,'unusable registered checkout')
            require(l.guest(p,'git','rev-parse','HEAD^').strip()==DEFRA,'private guest checkout lacks pinned public parent')
            mutate(l,p)
            if p in active: setup_model(l,p)
            l.stop(p)
    require(set(l.projects())==set(ids),'50 independent registrations not present')
    panes={}; last_boot={}; private_snapshots={}
    for stage in ('fresh','cold','migrated'):
        if stage=='migrated':
            relocate(l,ids)
            for p in active:
                l.bay('set-network',p,'balanced'); l.grant(p)
        for index,p in enumerate(active):
            if l.reuse:
                gentle_gate(l)
                if stage=='fresh': arm(l,p)
            l.admit(); panes[p]=l.pane(p); witness=eventually(lambda:live(l,p,sessions.get(p)),45,'fleet launch '+p)
            require(last_boot.get(p)!=witness['boot'],'fleet kernel not cold'); last_boot[p]=witness['boot']
            l.note('live-slot',stage=stage,project=p,slot=index+1,**witness)
            if l.reuse and (index+1)%5==0 and index<24:
                partial=dict(zip(active,parallel(lambda q:live(l,q,sessions.get(q)),active[:index+1])))
                require(all(partial.values()) and len({w['boot'] for w in partial.values()})==index+1,'partial wave lost live member')
                l.note('partial-cohort',stage=stage,live_count=index+1,records=partial,**l.resources())
        # All clients remain attached through sampling and completion. Do not count launch attempts.
        witness=dict(zip(active,parallel(lambda p:live(l,p,sessions.get(p)),active)))
        require(all(witness.values()) and len({v['boot'] for v in witness.values()})==25,'25 live unique guest kernels not observed')
        l.note('cohort',stage=stage,records=witness,**l.resources())
        replies=parallel(lambda p:turn(l,p,panes[p],stage,sessions.get(p)),active)
        require(len(set(replies))==25,'native identities collided'); sessions=dict(zip(active,replies))
        for p in active:
            cur=snapshot(l,p)
            if stage=='fresh': private_snapshots[p]=cur
            else: require(cur==private_snapshots[p],'fleet lost private work '+p)
            l.stop(p)
    require(len(l.projects())==50,'destination lost registrations'); l.note('fleet-pass',registered=50,live_per_wave=25,phases=['fresh','cold','migrated'])


def desktop_baseline(l):
    # Only this host-side observer gets the display address. Lab.env is unchanged.
    env={k:os.environ[k] for k in ('XDG_RUNTIME_DIR','WAYLAND_DISPLAY') if k in os.environ}
    fp=(l.evidence/'desktop.jsonl').open('x')
    try:
        l.desktop=subprocess.Popen([sys.executable,'-I',Path(__file__).with_name('desktop_probe.py').resolve()],
                                   cwd=l.root,env=env,stdout=fp,stdin=subprocess.DEVNULL)
    finally:
        fp.close()
    l.note('desktop-baseline-start')
    end=time.monotonic()+60
    while time.monotonic()<end:
        v=l.admit()
        require(v['available_mib']>=6400 and v['memory_full_avg10']<=.30,'desktop not quiet before experiment: '+str(v))
        time.sleep(1)
    require((l.evidence/'desktop.jsonl').stat().st_size>0,'no compositor baseline samples')
    l.note('desktop-baseline-end',monotonic=time.monotonic())


def kernel_oom_evidence(log):
    # The minimal guest kernel can omit VM event counters. Require a recorded
    # boot, not just an empty search result from a missing or rotated console.
    data=log.read_bytes().lower()
    require(data.startswith(b'[    0.') and data.endswith(b'\n') and
            not any(log.parent.glob('kernel.log.*')), 'incomplete guest kernel log')
    return any(marker in data for marker in (b'out of memory',b'oom-kill',b'oom_reaper',b'killed process'))


def guest_memory(l,p,kernel_log=None):
    text=l.guest(p,'awk',
                 '$1=="MemAvailable:" && $3=="kB" {print "available_kib", $2} '
                 '$1=="oom_kill" {print "oom_kills", $2}',
                 '/proc/meminfo','/proc/vmstat',record=False)
    sample={k:int(v) for k,v in (line.split() for line in text.splitlines())}
    if 'oom_kills' not in sample and kernel_log is not None:
        sample['kernel_oom_detected']=kernel_oom_evidence(kernel_log)
    l.note('guest-memory',project=p,**sample)
    if sample.get('available_kib',-1)<64*1024 or not (sample.get('oom_kills')==0 or sample.get('kernel_oom_detected') is False):
        l.guard_error=f'{p}: guest memory gate (need 64 MiB available, zero OOM kills): {sample}'
        raise RuntimeError(l.guard_error)


def defra_search(l,p):
    # Search the actual working tree, not the synthetic files in subdir.
    paths=l.guest(p,'git','-C','/work/repo','grep','-l','-F','fn ','--','*.rs').splitlines()
    require(paths and all(path.endswith('.rs') for path in paths),'no Defra Rust sources matched')
    l.note('defra-search',project=p,rust_files=len(paths))


def resident(l,ref,tasked,prestage=False,memory=None,agent='omp',work_pilot=False):
    """Measure resident working sets separately from the 50-save, three-wave protocol."""
    import time
    members={}; panes={}; logs={}; pilot_id=None
    l.note('resident-settings',agent=agent,memory_mib=512 if memory is None else memory,
           one_guest_pilot=memory is not None,work_pilot=work_pilot,prestage=prestage,tasked=tasked)
    def witness(p):
        w=live(l,p,agent=agent)
        if memory is not None and w: guest_memory(l,p,logs[p])
        return w
    def census():
        records=dict(zip(members,parallel(witness,members)))
        l.note('resident-probe',records=records,**l.admit())
        checked_cohort(members,records)
        l.note('resident-census',count=len(records))
    projects=[l.prefix+f'-{i:02d}' for i in range(25)]
    def configure(p):
        enroll(l,p,ref,agent,'balanced' if tasked else 'off',memory=512 if memory is None else memory)
        if memory is not None:
            vm=l.projects()[p]['vm']
            logs[p]=l.stores[l.registry]/'runtime/sandboxes'/vm/'logs/kernel.log'
        flags=['--offline','--approve','--provider','bench','--model','qwen'] if agent=='pi' else ['--offline','--auto-approve']
        l.bay('entry','--preset',agent,'--cwd',CWD,p,'--',*flags)
        configure_model(l,p,agent)  # Only a public name and a dummy key. No model service yet.
        require(l.guest(p,'git','rev-parse','HEAD','HEAD^').splitlines()==[l.revision,DEFRA],'wrong private Defra checkout')
    if prestage:
        for p in projects:
            gentle_gate(l)
            configure(p)
            if memory is not None and p==projects[0]:
                # Qualify one real, rendered agent at the new size before creating 24 more disks.
                pane=l.pane(p)
                l.screen(pane,'memory-pilot-ready','qwen')
                first=eventually(lambda:witness(p),45,'guest memory pilot')
                if work_pilot:
                    l.admit()
                    l.start_model()
                    l.grant(p)
                    pilot_id=turn(l,p,pane,'work-pilot',agent=agent)
                    l.bay('policy','revoke',p,'local')
                    guest_memory(l,p,logs[p])
                    defra_search(l,p)
                    guest_memory(l,p,logs[p])
                time.sleep(10)
                checked_cohort({p:first},{p:witness(p)})
                l.note('memory-pilot-pass',memory_mib=memory,**first)
            l.stop(p)
            l.note('prepared-slot',project=p)
        states=json.loads(l.bay('doctor').stdout)['backend']
        require(len(states)==len(projects) and set(states.values())=={'stopped'}
                and set(l.projects())==set(projects),'incomplete stopped boundary')
        l.note('stopped-boundary',count=len(projects),monotonic=time.monotonic())
    for i,p in enumerate(projects):
        gentle_gate(l)
        if not prestage: configure(p)
        panes[p]=l.pane(p)
        l.screen(panes[p],p+'-ready','qwen')
        sid=pilot_id if i==0 else None
        members[p]=eventually(lambda:live(l,p,sid,agent),45,'resident '+p)
        if sid:
            require(members[p]['boot']!=first['boot'],'work pilot did not cold resume')
            l.note('work-pilot-resumed',project=p,id=sid)
        l.note('live-slot',project=p,slot=i+1,**members[p],**l.admit())
        if memory is not None or (i+1)%5==0: census()
    # Unchanged process identities on both sides of a shared hold, not 25 serial boots.
    time.sleep(10)
    census()
    l.note('resident-pass',count=len(members),tasked=False)
    if tasked:
        if not work_pilot: l.start_model()
        ids=set()
        for p,pane in panes.items():
            l.admit(); l.grant(p)
            ids.add(turn(l,p,pane,'resident',pilot_id if p==projects[0] else None,agent))
            l.bay('policy','revoke',p,'local')
            if work_pilot:
                defra_search(l,p)
                guest_memory(l,p,logs[p])
        census()
        require(len(ids)==25,'non-unique conversation IDs')
        l.note('resident-task-pass',count=len(ids),submission_concurrency=1,inference_slots=1)


def checked_cohort(expected,observed):
    require(observed==expected and all(observed.values()) and
            len({v['boot'] for v in observed.values()})==len(expected),
            'resident cohort lost or replaced a foreground member')


def main():
    parser=argparse.ArgumentParser(description=__doc__); parser.add_argument('scenario',choices=['profiles','conversation','daypilot','onboard','fleet','resident'])
    parser.add_argument('--tasked',action='store_true',help='resident only: after 25 live, require individual local model replies and recheck the same cohort')
    parser.add_argument('--prestage',action='store_true',help='resident only: measure quiet Wayland desktop, prepare and stop all 25 before the cohort ramp')
    parser.add_argument('--resident-memory-mib',type=int,metavar='MIB',
                        help='resident --prestage only: qualify one live agent at this RAM size; recheck all guest identities and memory after each open')
    parser.add_argument('--resident-agent',choices=['omp','pi'],help='resident only: native agent in the supplied image (default omp)')
    parser.add_argument('--work-pilot',action='store_true',help='qualify a local turn and Defra source search before staging the remaining guests')
    parser.add_argument('--omp-pack',action='append',type=Path,default=[],help='onboard only: two synthetic native UUID.tar packs (selected first, attachment second)')
    parser.add_argument('--session-map',type=Path,default=BAY.parent/'session-map/bin/session-map',help='standalone Session Map executable for daypilot or onboard')
    parser.add_argument('--recovery-out',type=Path,metavar='ABS_NEW_DIRECTORY',help='daypilot/onboard: capture a recovery kit in this new directory')
    parser.add_argument('--recovery-key',type=Path,metavar='ABS_PRIVATE_KEY',help='daypilot/onboard: protect the kit with this separate private key file')
    parser.add_argument('--bay',type=Path,default=BAY/'bin/bay'); parser.add_argument('--image',type=Path,default=BUILD/'guest-image.tar')
    parser.add_argument('--reuse-stopped-fleet',type=Path,help='previous owned pressure-stopped 50-save run; one paced ramp only')
    parser.add_argument('--reuse-owner',help='expected 32-character owner of that registry')
    args=parser.parse_args()
    if (args.tasked or args.prestage or args.resident_agent) and args.scenario!='resident':
        parser.error('--tasked, --prestage and --resident-agent require resident')
    if args.resident_memory_mib is not None and (not args.prestage or not 128<=args.resident_memory_mib<=16384):
        parser.error('--resident-memory-mib requires --prestage and 128..16384 MiB')
    if args.work_pilot and (not args.tasked or args.resident_memory_mib is None):
        parser.error('--work-pilot requires --tasked, --prestage and --resident-memory-mib')
    if (args.scenario=='onboard' and len(args.omp_pack)!=2) or (args.scenario!='onboard' and args.omp_pack):
        parser.error('onboard requires exactly two --omp-pack files; other scenarios do not import host sessions')
    if args.recovery_out or args.recovery_key:
        if args.scenario not in ('daypilot','onboard') or not all(p and p.is_absolute() for p in (args.recovery_out,args.recovery_key)):
            parser.error('recovery requires daypilot or onboard and both --recovery-out and --recovery-key as absolute paths')
    l=Lab(args); ok=False
    l.recovery_out,l.recovery_key=args.recovery_out,args.recovery_key
    def stop(sig,frame): raise InterruptedError(l.guard_error or f'interrupted by signal {sig}')
    signal.signal(signal.SIGTERM,stop)
    try:
        if args.reuse_stopped_fleet is not None or args.reuse_owner is not None:
            require(args.scenario=='fleet' and args.reuse_stopped_fleet and args.reuse_owner,'reuse requires fleet and both --reuse options')
            v1=prior_inputs(l,args.reuse_stopped_fleet,args.reuse_owner)
        l.begin_guard()
        if args.prestage: desktop_baseline(l)
        if args.scenario in ('onboard','daypilot'): picker=daypilot.install_picker(l,args.session_map)
        l.preflight()
        if not l.reuse: v1=prepare(l)
        if args.scenario=='resident': resident(l,v1,args.tasked,args.prestage,args.resident_memory_mib,args.resident_agent or 'omp',args.work_pilot)
        elif args.scenario=='daypilot': daily(l,v1,picker)
        elif args.scenario=='onboard':
            from onboard import onboard
            onboard(l,v1,picker,args.omp_pack)
        else: {'profiles':profiles,'conversation':conversation,'fleet':fleet}[args.scenario](l,v1)
        ok=True
    except (Exception,KeyboardInterrupt) as exc:
        l.note('failure',scenario=args.scenario,error=str(exc)); print(str(exc),file=sys.stderr)
        try: l.failure_screens()
        except Exception as shot_error: l.note('capture-failure',error=str(shot_error))
    finally:
        try: l.close()
        except Exception as exc:
            l.note('cleanup-failure',error=str(exc)); print(str(exc),file=sys.stderr); ok=False
        ok = ok and l.guard_failure is None
        l.note('result',scenario=args.scenario,passed=ok); l.log.close()
    print(('PASS' if ok else 'FAIL')+': '+str(l.evidence),flush=True)
    return 0 if ok else 1


if __name__=='__main__': sys.exit(main())
