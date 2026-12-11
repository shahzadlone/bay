#!/usr/bin/env python3
"""Build a Docker-save archive offline from reviewed, hash-locked inputs."""
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile

BAY = Path(__file__).resolve().parents[1]
BUILD = BAY / '.build'
FIX = Path(os.environ.get('BAY_E2E_FIXTURES', BAY.parent / 'notes/experiments/bay/local/experiments/.lab'))
if not FIX.is_absolute():
    raise ValueError('BAY_E2E_FIXTURES must be an absolute path to reviewed test assets')
BASE = FIX / 'microtools/msb-image.tar'
BASE_SHA = '043a273fab91284ab21990461aa916e53c37b0b405030602d995c983774007c5'

def digest(path):
    with path.open('rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()

def add(tar, name, data, mode=0o644):
    h = tarfile.TarInfo(name)
    h.size, h.mode = len(data), mode
    tar.addfile(h, io.BytesIO(data))

def addfile(tar, path, name, mode=0o644):
    h = tarfile.TarInfo(name)
    h.size, h.mode = path.stat().st_size, mode
    with path.open('rb') as f:
        tar.addfile(h, f)

def main():
    import argparse
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--pi',action='store_true',help='build separate guest-pi-image.tar with Pi v1.9.1')
    pi=parser.parse_args().pi
    if digest(BASE) != BASE_SHA:
        raise SystemExit('wrong lab base image')
    BUILD.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=BUILD) as work:
        w = Path(work)
        go = BUILD/'toolchain/go/bin/go'
        if (go.parents[1]/'VERSION').read_text().splitlines()[0]!='go1.27.5':
            raise SystemExit('fixture requires pinned Go 1.27.5')
        subprocess.run([go,'build','-trimpath','-buildvcs=false','-ldflags=-buildid=','-o',w/'helper','./cmd/bay-guest'], cwd=BAY,check=True,env={'HOME':str(w),'TMPDIR':str(w),'PATH':'/usr/bin:/bin','GOENV':'off','GOWORK':'off','GOOS':'linux','GOARCH':'amd64','CGO_ENABLED':'0','GOTOOLCHAIN':'local','GOPROXY':'off','GOCACHE':str(BUILD/'gocache')})
        with tarfile.open(BASE) as source, tarfile.open(w/'tools.tar','w') as tools:
            with (w/'base.tar').open('wb') as dest:
                import shutil
                shutil.copyfileobj(source.extractfile('base.tar'),dest)
            with tarfile.open(w/'base.tar') as base:
                for name, tail in [('passwd', b'dev:x:1000:1000:Bay:/home/dev:/bin/sh\n'),('group',b'dev:x:1000:\n')]:
                    add(tools,'etc/'+name,base.extractfile('./etc/'+name).read()+tail)
            with tarfile.open(fileobj=source.extractfile('payload.tar'),mode='r|') as payload:
                for h in payload:
                    p = h.name.removeprefix('./')
                    if not (p.startswith('opt/bench/lib/') or p.startswith('lib64/') or p in {'usr/local/bin/omp','opt/bench/omp'}):
                        continue
                    h.name,h.mtime,h.uid,h.gid,h.uname,h.gname=p,0,0,0,'',''
                    tools.addfile(h,payload.extractfile(h) if h.isfile() else None)
            locks=(BAY/'images/apks.sha256').read_text()+(BAY/'images/git-apks.sha256').read_text()
            for lock in locks.splitlines():
                sha, file=lock.split(); apk=BUILD/'apks'/file
                if digest(apk)!=sha: raise SystemExit('wrong package: '+file)
                # APK v2 is concatenated gzip/tar streams (signature, metadata, data).
                with tarfile.open(apk,'r:gz',ignore_zeros=True) as package:
                    info=package.extractfile('.PKGINFO').read().decode().splitlines()
                    fields=filter(lambda s:s.startswith(('pkgname = ','pkgver = ','url = ','license = ','origin = ','commit = ')),info)
                    add(tools,'usr/local/share/licenses/bay/apks/'+file+'.txt',('\n'.join(fields)+'\n').encode())
                    for h in package:
                        if h.name.startswith('.') or h.isdir(): continue
                        if h.issym() or h.isfile() or h.islnk():
                            h.mtime,h.uid,h.gid,h.uname,h.gname=0,0,0,'',''
                            tools.addfile(h,package.extractfile(h) if h.isfile() else None)
            addfile(tools,w/'helper','usr/local/bin/bay-guest',0o755)
            for lock in (BAY/'images/licenses/SHA256SUMS').read_text().splitlines():
                sha,name=lock.split(); path=BAY/'images/licenses'/name
                if digest(path)!=sha:raise SystemExit('wrong license notice: '+name)
                addfile(tools,path,'usr/local/share/licenses/bay/'+name)
            addfile(tools,BAY/'images/pi-session.mjs','usr/local/share/bay/pi-session.mjs')
            if pi:
                release=BUILD/'pi-linux-x64.tar.gz'
                if digest(release)!='14ec898a01f6d0b7ab5a7ce4f91727a34f643ad4061bf1da33bdf3b9a0b242a0':
                    raise SystemExit('wrong Pi release')
                with tarfile.open(release) as archive:
                    for h in archive:
                        h.name='opt/'+h.name; h.mtime,h.uid,h.gid,h.uname,h.gname=0,0,0,'',''
                        tools.addfile(h,archive.extractfile(h) if h.isfile() else None)
                add(tools,'usr/local/bin/pi',b'#!/bin/sh\nexport LD_LIBRARY_PATH=/opt/bench/lib\nexec /opt/pi/pi "$@"\n',0o755)
        layers=['base.tar','tools.tar']; config={'architecture':'amd64','os':'linux','config':{'Env':['PATH=/usr/local/bin:/usr/bin:/bin:/sbin:/usr/sbin','HOME=/home/dev','TERM=xterm-256color'],'Cmd':['/bin/sh']},'rootfs':{'type':'layers','diff_ids':['sha256:'+digest(w/p) for p in layers]}}
        manifest=[{'Config':'config.json','RepoTags':['bay-pi:local' if pi else 'bay-guest:local'],'Layers':layers}]
        with tarfile.open(w/'image.tar','w') as out:
            add(out,'manifest.json',json.dumps(manifest,separators=(',',':')).encode());add(out,'config.json',json.dumps(config,separators=(',',':')).encode())
            for p in layers: addfile(out,w/p,p)
        os.replace(w/'image.tar',BUILD/('guest-pi-image.tar' if pi else 'guest-image.tar'))

if __name__=='__main__': main()
