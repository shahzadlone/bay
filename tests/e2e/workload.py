"""Synthetic public repo, reviewed profile, local inference and independent guest witnesses."""
import hashlib
import json
import re
import secrets
import struct
import time
import uuid
import zlib

from lab import FIX, digest, eventually, require

CWD='/work/repo/subdir'
SKILL='bay-seal'
DEFRA='9ec3af48c07d655bb974ca1f13e332ce1df5bcb3'
DEFRA_BUNDLE='e07e935300000b962cae43730ca2d5abd005bf67fad0a132c0d5ecdd3293cf0f'


def attachment_png():
    # An incompressible, valid PNG above omp's externalization threshold. Not a user's attachment.
    def chunk(tag,data):
        return struct.pack('!I',len(data))+tag+data+struct.pack('!I',zlib.crc32(tag+data))
    pixels=hashlib.shake_256(b'Bay public attachment fixture v1').digest(32*32*3)
    raster=b''.join(b'\0'+pixels[i:i+96] for i in range(0,len(pixels),96))
    return b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('!IIBBBBB',32,32,8,2,0,0,0))+chunk(b'IDAT',zlib.compress(raster))+chunk(b'IEND',b'')


def prepare(l):
    repo=l.root/'seed'; repo.mkdir()
    def git(*a):
        return l.cmd(['env','GIT_AUTHOR_DATE=2026-01-01T00:00:00Z','GIT_COMMITTER_DATE=2026-01-01T00:00:00Z','git',*a],cwd=repo).stdout.strip()
    git('init','-b','main','--template=')
    if l.fleet or l.scenario in ('daypilot', 'onboard'):
        base=FIX/'microtools/inputs/root/opt/bench/seed.bundle'
        require(digest(base)==DEFRA_BUNDLE,'public baseline bundle checksum mismatch')
        refs=set(git('bundle','list-heads',base).splitlines())
        require(refs=={DEFRA+' HEAD',DEFRA+' refs/heads/main'},'unexpected baseline bundle refs')
        git('fetch','--no-tags','--no-write-fetch-head',base,'refs/heads/main')
        git('update-ref','refs/heads/main',DEFRA)
        require(not git('ls-tree','HEAD','--','subdir'),'fixture path collides with public baseline')
        git('read-tree','HEAD')  # Commit the new fixture on the exact baseline without checking out host code.
        l.note('verified-baseline',repo='sourcenetwork/defradb.rs',head=DEFRA,public_bundle_sha256=DEFRA_BUNDLE)
    (repo/'subdir').mkdir()
    (repo/'subdir/fixture.txt').write_text('BAY-VIM-FILE\n')
    (repo/'subdir/pixel.png').write_bytes(attachment_png())
    git('add','--','subdir'); git('-c','user.name=Bay Fixture','-c','user.email=fixture@invalid','commit','-m','synthetic acceptance fixture')
    l.revision=git('rev-parse','HEAD'); l.bundle=l.root/'fixture.bundle'; git('bundle','create',l.bundle,'HEAD','refs/heads/main')
    l.canary=l.root/'host-only'; l.canary.write_text(secrets.token_hex(16))
    l.curated=l.root/'curated'; l.curated.mkdir()
    # Use the archive SHA, not stdout formatting, as the lock on enroll.
    l.bay('image','add','--sha256',l.image_hash,l.image,timeout=180)
    l.note('input-locks',image=l.image_hash,revision=l.revision,attachment=hashlib.sha256(png).hexdigest())
    return publish(l,1)


def publish(l,n):
    d=l.curated
    (d/'vimrc').write_text(f'nnoremap ,v :call setline(1, "MAPPED-V{n}")<CR>\n')
    (d/'skill').write_text(f'---\nname: {SKILL}\ndescription: Acceptance seal generation {n}.\n---\nReport seal generation {n}.\n')
    (d/'inputrc').write_text('set bell-style none\n')
    (d/'config').write_text('startup: {setupWizard: false, changelogMode: hidden}\nmodelRoles: {default: bench/qwen, smol: bench/qwen, slow: bench/qwen}\ndefaultThinkingLevel: off\n')
    files=[('vimrc','.vimrc','managed'),('skill',f'.agent/skills/{SKILL}/SKILL.md','managed'),('inputrc','.inputrc','seed'),('config','.omp/agent/config.yml','seed')]
    m=d/'profile.json'; m.write_text(json.dumps({'version':1,'files':[dict(zip(('from','to','mode'),row)) for row in files]}))
    reviewed=l.bay('profile','diff','--channel','stable',m).stdout
    hits=re.findall(r'(?m)^digest ([a-f0-9]{64})\s*$',reviewed); require(len(hits)==1,'missing unique reviewed profile digest: '+reviewed[-500:])
    h=hits[0]; l.bay('profile','publish','--channel','stable','--approve-scope',h); l.note('published',version=n,digest=h)
    return h


def enroll(l,p,ref,entry,net,*,memory=768,expect=True):
    l.admit()
    folder=l.root/'folders'/p; (folder/'nested').mkdir(parents=True,exist_ok=True)
    proc=l.bay('enroll','--network',net,'--cwd',CWD,'--memory',str(memory),'--cpus','1','--image',l.image_hash,
               '--bind',folder,'--repo',l.bundle,'--entry',entry,'--profile',ref,p,timeout=180,expect=expect)
    if expect:
        record=l.projects()[p]; require(record['phase']=='stopped' and record['revision']==l.revision,'new project not provisioned/cold')
    return proc


def setup_model(l,p):
    l.grant(p)
    configure_model(l,p)


def configure_model(l,p,agent='omp'):
    # Guest-side model selection is not a grant. This also permits an offline UI.
    cfg={'providers':{'bench':{'api':'openai-completions','baseUrl':'http://127.0.0.1:48891/local/v1',
          'apiKey':'offline-test-only','models':[{'id':'qwen','name':'qwen','contextWindow':32768,
                                                 'maxTokens':64,'reasoning':False,'input':['text']}]}}}
    if agent=='pi':
        cfg['providers']['bench']['models'][0]['cost']={k:0 for k in ('input','output','cacheRead','cacheWrite')}
        l.guest(p,'sh','-ec','mkdir -p "$HOME/.pi/agent"; cat > "$HOME/.pi/agent/models.json"',data=json.dumps(cfg))
    else:
        l.guest(p,'sh','-ec','cat > "$HOME/.omp/agent/models.yml"',data=json.dumps(cfg))


def skill(l,p,n):
    out=l.guest(p,'omp','skill','list','--json')
    listing=json.loads(out)
    def visit(node):
        if isinstance(node,dict):
            if node.get('name')==SKILL and node.get('description')==f'Acceptance seal generation {n}.': return True
            return any(visit(v) for v in node.values())
        return isinstance(node,list) and any(visit(v) for v in node)
    require(visit(listing),'native omp skill discovery lacks fixture generation '+str(n))
    l.note('omp-skill',project=p,name=SKILL,version=n)


def snapshot(l,p):
    # Compare Git object identity, both index/worktree diffs, untracked data, seed/override and managed link.
    return l.guest(p,'sh','-ec','''git rev-parse HEAD; git status --short; git diff --cached --binary | sha256sum
    git diff --binary | sha256sum; sha256sum subdir/pixel.png note "$HOME/.inputrc" "$HOME/.vimrc.local" "$HOME/.vimrc"
    readlink "$HOME/.vimrc"; vim --version | head -n1; omp --version''')


def mutate(l,p):
    l.guest(p,'sh','-ec','''printf '%s\\n' "$1" > note; printf 'staged\\n' > staged; git add -- staged
    printf 'WIP\\n' >> subdir/fixture.txt; printf 'private override\\n' > "$HOME/.vimrc.local"
    printf 'local seed\\n' > "$HOME/.inputrc"''','sh',p)


def histories(l,p,agent='omp'):
    raw=l.guest(p,'sh','-ec','''d="$HOME/.$1/agent/sessions"
    for f in "$d"/*.jsonl "$d"/*/*.jsonl; do
    [ -f "$f" ] || continue; printf '\\nBAY_FILE %s\\n' "$f"; cat "$f"; done''','sh',agent,record=False)
    docs={}
    for section in raw.split('\nBAY_FILE ')[1:]:
        filename,body=section.split('\n',1)
        rows=[]
        for line in body.splitlines():
            if not line.strip(): continue
            try: rows.append(json.loads(line))
            except json.JSONDecodeError:
                # May race one append; don't count an incomplete record.
                if line!=body.splitlines()[-1]: raise
        header=next((r for r in rows if r.get('type')=='session'),None)
        if header:
            require(header['id'] not in docs,'ambiguous native id'); docs[header['id']]=(filename,header,rows)
    return docs


def live(l,p, sid=None,agent='omp'):
    # Prove active process cwd and argv using kernel state, not a prompt, manifest cwd or a transcript header.
    data=l.guest(p,'sh','-ec','''cat /proc/sys/kernel/random/boot_id
    for d in /proc/[0-9]*; do case "$(readlink "$d/exe" || :)" in */"$1"|*/"$1"-linux-*)
        printf '%s\\t%s\\t' "${d##*/}" "$(readlink "$d/cwd")"; tr '\\000' ' ' < "$d/cmdline"; echo;; esac; done''','sh',agent,record=False)
    # tr renders the final NUL as one space for *every* process. Strip that
    # delimiter per row, not whitespace from whichever process happens to be last.
    lines=data.splitlines(); procs=[line.removesuffix(' ').split('\t',2) for line in lines[1:] if '\t' in line]
    # Omp's tool worker daemon is not a second interactive conversation. Pin the witness to the actual tmux pane leader.
    procs=[row for row in procs if '__omp_worker_daemon' not in row[2].split()]
    if not procs: return None
    require(len(procs)==1 and procs[0][1]==CWD,f'unexpected actual {agent} process set/cwd: '+repr(procs))
    pane=l.guest(p,'tmux','-S','/home/dev/.bay/tmux.sock','display-message','-p','-t','=bay:','#{pane_pid}',record=False).strip()
    require(procs[0][0]==pane,'native process is not the displayed terminal leader')
    if sid:
        flag='--session' if agent=='pi' else '--resume'
        require(sid in procs[0][2] and flag in procs[0][2].split(),'cold process did not explicitly resume expected native history: '+procs[0][2])
    return dict(boot=lines[0],pid=procs[0][0],cwd=procs[0][1],argv=procs[0][2])


def turn(l,p,pane,stage,sid=None,agent='omp'):
    witness=eventually(lambda:live(l,p,sid,agent),45,'live native '+agent)
    # Wait for a rendered model label before sending keys; a spawned process isn't a ready TUI.
    l.screen(pane,stage+'-'+p+'-ready','qwen',60)
    ready=time.monotonic()
    nonce=secrets.token_hex(4)
    l.send(pane,f'Fixture {nonce}. What is 12 plus 7? Answer only with the decimal number.')
    # Keep the independently observed process even if a safety stop interrupts
    # inference. A submission is not credited as a persisted native turn.
    l.note('prompt-submitted',project=p,stage=stage,pane=pane,nonce=nonce,**witness)
    def proof():
        for native,(path,h,rows) in histories(l,p,agent).items():
            msgs=[r['message'] for r in rows if r.get('type')=='message']
            index=next((i for i,m in enumerate(msgs) if m.get('role')=='user' and nonce in str(m.get('content'))),None)
            if index is None: continue
            for m in msgs[index+1:]:
                if m.get('role')!='assistant': continue
                require(m.get('stopReason') not in ('error','aborted'), 'local turn failed: '+str(m.get('errorMessage',m.get('stopReason')))[:500])
                text=' '.join(b.get('text','') for b in m['content'] if b.get('type')=='text')
                if not text.strip(): continue
                require(m.get('model')=='qwen' and m.get('provider')=='bench','reply not from private local model')
                require(h['cwd']==CWD and (sid is None or sid==native),'wrong conversation/cwd')
                l.note('native-turn',project=p,stage=stage,id=native,path=path,nonce=nonce,reply=text[:180],correct=bool(re.search(r'\b19\b',text)),**witness)
                l.note('turn-timing',stage=stage,project=p,launch_to_ready_sample_s=round(ready-l.launch_time[pane],3),submission_to_persisted_s=round(time.monotonic()-ready,3))
                shot=l.cmd([*l.herd,'pane','read',pane,'--source','recent','--lines','45','--format','text']).stdout
                (l.evidence/(stage+'-'+p+'-reply.screen.txt')).write_text(shot)
                return native
        return None
    return eventually(proof,180,'persisted real assistant response to '+nonce)


def decoy_attachment(l,p):
    # A *second*, newer native journal in exactly the same cwd: --continue would pick the wrong one.
    sid=str(uuid.uuid4())
    proc=l.bay('exec',p,'--','omp','--cwd',CWD,'--offline','--model','bench/qwen','--session-id',sid,
               '--max-time','60','-p','@'+CWD+'/pixel.png','Reply with the number 5.',timeout=90,expect=False)
    docs=histories(l,p); require(sid in docs,'native attachment journal missing: '+(proc.stderr or proc.stdout)[-500:])
    _,hdr,rows=docs[sid]; require(hdr['cwd']==CWD,'wrong attachment cwd')
    expected=set(re.findall(r'blob:sha256:([a-f0-9]{64})',json.dumps(rows)))
    require(expected,'omp did not externalize a native attachment; raw repo image alone is insufficient')
    verify_blobs(l,p,sid,expected); return sid,expected


def verify_blobs(l,p,sid,expected):
    _,_,rows=histories(l,p)[sid]
    refs=set(re.findall(r'blob:sha256:([a-f0-9]{64})',json.dumps(rows)))
    require(refs==expected,'attachment references changed')
    for blob in refs:
        actual=l.guest(p,'sha256sum','/home/dev/.omp/agent/blobs/'+blob).split()[0]
        require(blob==actual,'attachment content mismatch')
    l.note('native-blobs',project=p,id=sid,hashes=sorted(refs))
