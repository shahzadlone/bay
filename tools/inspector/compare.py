#!/usr/bin/env -S python3 -I
"""Exercise both inspectors on one synthetic snapshot, never the user's display."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import uuid


def fixture():
    rows = []
    for i, (name, barrier, phase) in enumerate([
        ('atlas', 'Process', 'running'), ('birch', 'Container', 'stopped'),
        ('cobalt', 'microVM', 'VM custody'), ('delphi', 'gVisor', 'detached'),
        ('ember', 'Full VM', 'stopped'), ('field-' + 'a' * 58, 'Process', 'unknown'),
    ]):
        rows.append(dict(id=str(uuid.uuid5(uuid.NAMESPACE_DNS, name + '.example')), name=name,
                         mode='Live' if not i else 'Draft', barrier=barrier, phase=phase,
                         settings='pending' if i == 1 else 'current', attention=i in (1, 5),
                         git='GitHub · 2 dirty · 1 ahead, 0 behind' if not i else 'Not inspected',
                         memory='768 MiB' if not i else 'Unavailable', memory_percent=12 if not i else None,
                         processes='4' if not i else 'Unavailable', history='5 retained · not verified',
                         recent=['#5   Stop', '#4   Timer', '#3   Manual · session',
                                 '#2   Stop', '#1   Beginning · protected']))
    return dict(schema=1, captured='2026-01-01T12:00:00Z', rows=rows)


def tree_kib(pid):
    # Proportional memory, including surviving renderer descendants. Never
    # enumerate unrelated processes on the operator's desktop.
    here = Path('/proc') / str(pid)
    try:
        total = next(int(s.split()[1]) for s in (here / 'smaps_rollup').read_text().splitlines()
                     if s.startswith('Pss:'))
    except (FileNotFoundError, ProcessLookupError, PermissionError):
        return None
    for children in here.glob('task/*/children'):
        try:
            pids = children.read_text().split()
        except (FileNotFoundError, ProcessLookupError):
            continue
        for child in pids:
            charge = tree_kib(child)
            if charge is None:
                return None
            total += charge
    return total


def accessibility(pid):
    import gi
    gi.require_version('Atspi', '2.0')
    from gi.repository import Atspi
    desktop = Atspi.get_desktop(0)
    applications = (desktop.get_child_at_index(i) for i in range(desktop.get_child_count()))
    pending = [app for app in applications if app and app.get_process_id() == pid]
    roles = set()
    for _ in range(256):
        if not pending:
            break
        node = pending.pop()
        if node is not None:
            roles.add(node.get_role_name())
            pending.extend(node.get_child_at_index(i) for i in range(min(128, node.get_child_count())))
    return sorted(roles)


def capture(binary, out, scale, data):
    import gi
    gi.require_version('Gdk', '3.0')
    from gi.repository import Gdk
    env = dict(os.environ, GDK_SCALE=str(scale), WINIT_X11_SCALE_FACTOR=str(scale),
               LIBGL_ALWAYS_SOFTWARE='1', WEBKIT_DISABLE_DMABUF_RENDERER='1', GTK_A11Y='1')
    label = f'{binary.name}-{scale}'
    def x(*args):
        return subprocess.check_output(['xdotool', *args], text=True, timeout=12).strip()
    with tempfile.TemporaryFile() as stream:
        stream.write(data)
        stream.seek(0)
        start = time.monotonic()
        child = subprocess.Popen([binary], env=env, stdin=stream)
    try:
        while True:
            match = subprocess.run(['xdotool', 'search', '--all', '--onlyvisible', '--pid',
                                    str(child.pid), '--name', '^Bay Inspector$'],
                                   text=True, capture_output=True, timeout=2)
            if match.returncode == 0:
                window = match.stdout.splitlines()[0]
                break
            if time.monotonic() - start > 12 or child.poll() is not None:
                raise RuntimeError(f'{label} did not map an inspector window')
            time.sleep(.02)
        mapped = round((time.monotonic() - start) * 1000)
        x('windowfocus', '--sync', window)
        def image(suffix, expected, geometry=None):
            deadline = time.monotonic() + 12
            path = out / f'{label}-{suffix}.png'
            while True:
                geom = dict(line.split('=', 1) for line in x('getwindowgeometry', '--shell', window).splitlines())
                rect = [int(geom[k]) for k in ('X', 'Y', 'WIDTH', 'HEIGHT')]
                frame = Gdk.pixbuf_get_from_window(Gdk.get_default_root_window(), *rect)
                frame.savev(str(path), 'png', [], [])
                observed = ''
                # Text in independent columns can be misread as a single line.
                for layout in ('6', '11'):
                    observed += subprocess.check_output(
                        ['tesseract', str(path), 'stdout', '--psm', layout], text=True, timeout=6,
                        env=dict(os.environ, OMP_THREAD_LIMIT='1')).lower()
                    if (not geometry or rect[2:] == geometry) and all(term in observed for term in expected):
                        return rect[2:]
                if time.monotonic() >= deadline or child.poll() is not None:
                    raise RuntimeError((label, suffix, expected, observed))
                time.sleep(.12)

        size = image('start', ['atlas', '768', 'process'])
        try:
            pss = tree_kib(child.pid)
        except PermissionError:
            pss = None
        if scale == 1:
            x('key', 'Down')
            image('down', ['birch', 'pending', 'container'])
            x('key', 'ctrl+f')
            time.sleep(.45)
            x('type', '--delay', '160', 'cobalt')
            image('search', ['cobalt', 'microvm'])
            x('key', 'Escape')
            image('clear', ['atlas', 'delphi', 'microvm'])
            x('key', 'ctrl+f')
            time.sleep(.45)
            x('type', '--delay', '160', 'zzzz')
            image('empty', ['no match'])
            x('key', 'Escape')
            image('restored', ['atlas', 'delphi', 'microvm'])
            x('mousemove', '--window', window, '90', '196', 'click', '1')
            image('pointer', ['atlas', '768'])
            x('windowsize', '--sync', window, '660', '470')
            image('narrow', ['atlas', 'process', 'esc'], [660, 470])
            x('key', 'Page_Down', 'Page_Down')
            image('history', ['beginning', 'protected'])
            x('key', 'Page_Up', 'Page_Up')
            image('overview', ['uuid', 'process'])
        print(json.dumps(dict(renderer=label, mapped_ms=mapped, size=size, pss_kib=pss,
                              bytes=binary.stat().st_size, atspi_roles=accessibility(child.pid))), flush=True)
    finally:
        child.terminate()
        try:
            child.wait(5)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()


def main():
    p=argparse.ArgumentParser()
    p.add_argument('out', type=Path)
    p.add_argument('binary',type=Path,nargs='+')
    args = p.parse_args()
    # Never use a preexisting session bus, credentials, home or display.
    with tempfile.TemporaryDirectory() as home:
        env = {k:os.environ[k] for k in ('PATH','LD_LIBRARY_PATH','XDG_DATA_DIRS') if k in os.environ}
        env.update(HOME=home, XDG_RUNTIME_DIR=home, LANG='C.UTF-8')
        subprocess.run(['xvfb-run','-a','-s','-screen 0 2304x1620x24 -nolisten tcp',
                        'dbus-run-session','--',sys.executable,'-IB','-c',
                        'import runpy,sys; runpy.run_path(sys.argv[1])["exercise"](sys.argv[2:])',
                        __file__, str(args.out), *map(str, args.binary)], check=True, env=env, timeout=120)


def exercise(argv):
    import gi
    gi.require_version('Gdk','3.0')
    from gi.repository import Gdk
    Gdk.init([])
    p=argparse.ArgumentParser()
    p.add_argument('out', type=Path)
    p.add_argument('binary',type=Path,nargs='+')
    args=p.parse_args(argv)
    args.out.mkdir(mode=0o700,parents=True,exist_ok=True)
    data=json.dumps(fixture()).encode()
    for binary in args.binary:
        malformed=subprocess.run([binary.resolve()],input=b'{',capture_output=True,timeout=5)
        assert malformed.returncode != 0
        for scale in (1,2):
            capture(binary.resolve(),args.out,scale,data)

if __name__=='__main__':
    main()
