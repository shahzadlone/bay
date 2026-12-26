"""One separately timed gentler ramp, from a *completed, owned* saved-cohort boundary."""
import json
import os
import re
import shlex
import stat
import time

from lab import require
from workload import CWD, DEFRA, DEFRA_BUNDLE, setup_model


def private(path, directory):
    st=path.lstat()
    require((stat.S_ISDIR if directory else stat.S_ISREG)(st.st_mode) and st.st_uid==os.geteuid() and not (st.st_mode&0o077),f'not a private owned fixture: {path}')


def prior_inputs(l, source, owner):
    source=source.absolute()
    require(source==source.resolve() and source.parent==l.root.parent and re.fullmatch(r'e[a-z0-9_]{8}',source.name), 'require a previous e… directory in the same run root, no symlinks')
    private(source,True)
    claim=source/'gentle-ramp.claim'
    require(not os.path.lexists(claim),'continuation already claimed; do not retry the ramp')
    for d in ('s','s/images','s/projects','proof','curated','seed','folders'): private(source/d,True)
    private(source/'fixture.bundle',False)
    receipt=source/'proof/events.jsonl'; private(receipt,False); private(source/'s/owner',False)
    require(re.fullmatch('[a-f0-9]{32}',owner) and (source/'s/owner').read_text().strip()==owner,'prior registry owner mismatch')
    rows=[json.loads(row) for row in receipt.read_text().splitlines()]
    require(len(rows)>=3 and rows[-1].get('event')=='result' and rows[-1].get('scenario')=='fleet' and
            rows[-1].get('passed') is False and rows[-2].get('event')=='cleanup' and rows[-2].get('errors')==[],
            'expected a closed safety-stopped fleet run')
    failures=[i for i,r in enumerate(rows) if r['event']=='failure']
    require(len(failures)==1 and rows[failures[0]]['error'].startswith('host reserve/pressure gate:'),
            'expected an initial host reserve/pressure stop')
    before,after=rows[:failures[0]],rows[failures[0]+1:]
    require(not any(r['event'] in ('native-turn','reuse-boundary') for r in before),'not an unused initial fleet boundary')
    baseline=next(r for r in before if r['event']=='verified-baseline'); inputs=next(r for r in before if r['event']=='input-locks')
    require(baseline['head']==DEFRA and baseline['public_bundle_sha256']==DEFRA_BUNDLE,'prior cohort lacks pinned public baseline')
    census=[r['states'] for r in after if r['event']=='shutdown-census' and r['registry']=='s']
    require(len(census)==1 and len(census[0])==50 and set(census[0].values())=={'stopped'},'no prior 50-stopped census')
    commands=[r for r in before if r['event']=='command' and r['registry']=='s']
    cmds=[r['argv'] for r in commands if r['rc']==0]
    enrolled=[a[-1] for a in cmds if a[1:2]==['enroll']]
    require(len(enrolled)==50,'expected 50 completed enrollments before the stop')
    prefix=enrolled[0].rsplit('-',1)[0]
    require(re.fullmatch('p[0-9a-f]{6}',prefix) and enrolled==[prefix+f'-{i:02}' for i in range(50)],'prior IDs are not an exact complete cohort')
    checked={a[2] for a in cmds if a[1:2]==['exec'] and a[-3:]==['git','rev-parse','HEAD^']}
    require(checked==set(enrolled),'prior guest baseline verification incomplete')
    require({a[2] for a in cmds if a[1:2]==['stop']}==set(enrolled),'initial save of all 50 projects was not completed before the stop')
    entered=set()
    for row in commands:
        a=row['argv']
        # The watchdog can interrupt pane run after Herdr received it but before its
        # return code is logged. Workspace creation is recorded *before* dispatch.
        if 'workspace' in a and 'create' in a:
            p=a[a.index('--label')+1]
        elif 'pane' in a and 'run' in a:
            tail=shlex.split(a[-1]); require(tail[-3:-1]==['open','--id'],'unexpected prior pane command')
            p=tail[-1]
        else: continue
        require(p in enrolled,'unexpected prior pane project'); entered.add(p)
    active=[p for p in enrolled if p not in entered][:25]; require(len(active)==25,'fewer than 25 previously unopened entries')
    image=inputs['image']; require(re.fullmatch('[a-f0-9]{64}',image),'invalid old image lock')
    l.image=source/'s/images'/(image+'.tar'); private(l.image,False)
    v1=next(r['digest'] for r in before if r['event']=='published' and r['version']==1)
    # Claim the measurement, not just its first boot: an admission stop must not
    # be retried until it happens to pass. O_EXCL also arbitrates concurrent callers.
    try:
        with claim.open('x') as out: out.write(str(l.root)+'\n')
    except FileExistsError:
        raise RuntimeError('continuation already claimed; do not retry the ramp') from None
    l.reuse=dict(source=source,owner=owner,ids=enrolled,active=active,entered=sorted(entered),census=census[0],image=image)
    l.prefix=prefix; l.revision=inputs['revision']; l.curated=source/'curated'; l.bundle=source/'fixture.bundle'
    return v1


def accept_store(l,v1):
    r=l.reuse; src=r['source']; path=src/'s'; require(l.image_hash==r['image'],'retained image SHA mismatch')
    def query(*args): return l.cmd(['env','BAY_HOME='+str(path),l.bin,*args]).stdout
    projects=json.loads(query('list','--json')); doctor=json.loads(query('doctor')); require(query('owner').strip()==r['owner']==doctor['owner'],'owner changed')
    require(len(projects)==50 and {p['id'] for p in projects}==set(r['ids']) and
            {p['vm'] for p in projects}==set(r['census']) and doctor['backend']==r['census'],'project/VM census changed')
    for p in projects:
        require(p['owner']==r['owner'] and p['phase']=='stopped' and p['image']==r['image'] and p['applied']==p['profile']==v1 and p['revision']==l.revision and p['binding']==str(src/'folders'/p['id']) and p['network']=='balanced' and p['entry_kind']=='omp' and p['cwd']==CWD and p['memory_mib']==768 and p['cpus']==1,'owned saved project changed: '+p['id'])
        require(not (p.get('conversation') or p.get('conversations')),'previous run contains remembered conversations; refusing replay')
    l.stores['s']=path
    l.note('reuse-boundary',owner=r['owner'],ids=r['ids'],excluding=r['entered'],active=r['active'],source=src.name,revision=l.revision,image=l.image_hash,prior_state='50 stopped')


def gentle_gate(l):
    # No queued storm and no automatic retry of a failed safety gate. Require sustained low pressure before boot.
    end=time.monotonic()+40; stable=None
    while True:
        val=l.admit(); now=time.monotonic()
        if val['memory_full_avg10']<=0.30 and val['available_mib']>=6400:
            stable=now if stable is None else stable
            if now<=end and now-stable>=8: return
        else: stable=None
        if now >= end:
            l.refuse('foreground', val, 'no eight-second window with host full memory PSI avg10 <=0.30% and >=6400 MiB available')
            l.guard_error = 'gentle ramp admission timeout; no eight-second low-pressure window: '+str(val)
            raise RuntimeError(l.guard_error)
        time.sleep(2)


def arm(l,p):
    prior=json.loads(l.bay('policy','list',p).stdout)
    require(len(prior)<=1 and all(g['name']=='local' and g['kind']=='model' and g['model']=='qwen' and re.fullmatch(r'http://127\.0\.0\.1:[0-9]+/v1/chat/completions',g['url']) for g in prior),'unexpected service grant in saved fixture')
    if prior: l.bay('policy','revoke',p,'local')
    witness=l.guest(p,'sh','-ec','''git rev-parse HEAD HEAD^; cat note
    dir="$HOME/.omp/agent/sessions"
    if test -e "$dir" || test -L "$dir"; then
        test -d "$dir" && ! test -L "$dir" || exit 1
        first=$(find "$dir" -type f -name "*.jsonl" -print -quit)
        test -z "$first"
    fi''')
    require(witness.splitlines()==[l.revision,DEFRA,p],'wrong private checkout or previously used journal')
    setup_model(l,p)
