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


def accessible_nodes(pid):
    import gi
    gi.require_version('Atspi', '2.0')
    from gi.repository import Atspi
    desktop = Atspi.get_desktop(0)
    applications = (desktop.get_child_at_index(i) for i in range(desktop.get_child_count()))
    pending = [app for app in applications if app and app.get_process_id() == pid]
    for _ in range(256):
        if not pending:
            break
        node = pending.pop()
        if node is not None:
            yield node, node.get_role_name()
            pending.extend(node.get_child_at_index(i) for i in range(min(128, node.get_child_count())))

def accessibility(pid):
    return sorted({role for _, role in accessible_nodes(pid)})


def check_guide(pid, workspace, template, *, all_commands=False, ident=None):
    import gi
    gi.require_version('Atspi', '2.0')
    from gi.repository import Atspi
    ident = ident or str(uuid.uuid5(uuid.NAMESPACE_DNS, workspace + '.example'))
    deadline = time.monotonic() + 4
    while True:
        labels = [Atspi.Text.get_text(node, 0, -1).strip() for node, role in accessible_nodes(pid)
                  if role != 'entry' and 'Text' in node.get_interfaces()]
        # WebKit exposes both the code element and its text child.
        commands = {text for text in labels if text.startswith('bay ')}
        # Keep the approved read-only set independent of the renderer.
        allowed = {f'bay {command.format(ident)}' for command in (
            'status {} --compact --git', 'plan {}', 'resources {}', 'checkpoint list --id {}',
            'terminals --id {}', 'policy required --id {}', 'policy runtime --id {}',
            'policy audit --capacity --id {}', 'config explain --id {}')}
        expected = allowed if all_commands else {template.format(ident)}
        if (f'{workspace} · {ident}' in labels and commands == expected
                and f'{len(expected)} of {len(allowed)} commands' in labels):
            return
        if time.monotonic() >= deadline:
            raise RuntimeError(('command reference', workspace, labels))
        time.sleep(.1)


def wait_for_library(pid):
    deadline = time.monotonic() + 4
    while True:
        fields = [node.get_name() for node, role in accessible_nodes(pid) if role == 'entry']
        if fields == ['Find a workspace by name or UUID']:
            return
        if time.monotonic() >= deadline:
            raise RuntimeError(('workspace search not restored', fields))
        time.sleep(.05)


def capture(binary, out, scale, data, theme=None, live=False, watch=False):
    import gi
    gi.require_version('Gdk', '3.0')
    from gi.repository import Gdk
    env = dict(os.environ, GDK_SCALE=str(scale), WINIT_X11_SCALE_FACTOR=str(scale),
               LIBGL_ALWAYS_SOFTWARE='1', WEBKIT_DISABLE_DMABUF_RENDERER='1', GTK_A11Y='1')
    label = f'{binary.name}-{scale}'
    if theme:
        label += '-' + theme
        config = Path(env['HOME']) / theme
        settings = config / 'gtk-3.0/settings.ini'
        settings.parent.mkdir(parents=True, exist_ok=True)
        settings.write_text(f'[Settings]\ngtk-theme-name={theme}\n')
        env['XDG_CONFIG_HOME'] = str(config)
    def x(*args):
        return subprocess.check_output(['xdotool', *args], text=True, timeout=12).strip()
    if watch:
        from datetime import datetime, timedelta, timezone
        label += '-watch'
        start = time.monotonic()
        child = subprocess.Popen([binary, '--watch'], env=env, stdin=subprocess.PIPE)
        def publish(rows, age=0):
            captured = datetime.now(timezone.utc) - timedelta(seconds=age)
            frame = dict(schema=1, captured=captured.isoformat().replace('+00:00', 'Z'), rows=rows)
            child.stdin.write(json.dumps(frame).encode() + b'\n')
            child.stdin.flush()
    else:
        with tempfile.TemporaryFile() as stream:
            stream.write(data)
            stream.seek(0)
            start = time.monotonic()
            child = subprocess.Popen([binary], env=env, stdin=stream)
    try:
        if watch:
            rows = json.loads(data)['rows']
            publish(rows, age=60)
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
        def device(*values):
            return [value * scale for value in values]
        def image(suffix, expected, geometry=None, palette=None):
            deadline = time.monotonic() + 12
            path = out / f'{label}-{suffix}.png'
            while True:
                geom = dict(line.split('=', 1) for line in x('getwindowgeometry', '--shell', window).splitlines())
                rect = [int(geom[k]) for k in ('X', 'Y', 'WIDTH', 'HEIGHT')]
                frame = Gdk.pixbuf_get_from_window(Gdk.get_default_root_window(), *rect)
                if theme:
                    background = 255 if (palette or theme) == 'HighContrast' else 0
                    pixels = frame.get_pixels()
                    def pixel(x, y):
                        x, y = device(x, y)
                        offset = y * frame.get_rowstride() + x * frame.get_n_channels()
                        return pixels[offset:offset+3]
                    # OCR cannot distinguish a focus change or palette repaint.
                    # Wait for selection and focus in the same frame we inspect.
                    if suffix.startswith('returned-') and (
                            pixel(20, 196) != bytes([255-background])*3
                            or pixel(20, 270) != bytes([background])*3):
                        if time.monotonic() >= deadline:
                            raise RuntimeError((label, suffix, 'library not repainted'))
                        time.sleep(.05)
                        continue
                    if suffix in ('down', 'focus', 'enter') or palette:
                        search = suffix == 'focus' or palette is not None
                        paper, ink = bytes([background])*3, bytes([255-background])*3
                        if (pixel(190, 270) != ink or pixel(7, 270) != (paper if search else ink)
                                or pixel(16, 143) != (ink if search else paper)):
                            if time.monotonic() >= deadline or child.poll() is not None:
                                frame.savev(str(path), 'png', [], [])
                                raise RuntimeError((label, suffix, 'selection or focus not painted'))
                            time.sleep(.05)
                            continue
                frame.savev(str(path), 'png', [], [])
                observed = ''
                # Text in independent columns can be misread as a single line.
                for layout in ('6', '11'):
                    observed += subprocess.check_output(
                        ['tesseract', str(path), 'stdout', '--psm', layout], text=True, timeout=6,
                        env=dict(os.environ, OMP_THREAD_LIMIT='1')).lower()
                    # Tesseract may join adjacent words inside badges ("NoFlags").
                    compact = ''.join(observed.split())
                    if (not geometry or rect[2:] == geometry) and all(
                            term.replace(' ', '') in compact for term in expected):
                        if theme:
                            if suffix in ('commands', 'commands-history', 'commands-empty'):
                                assert pixel(231, rect[3]//(2*scale)) == bytes([background])*3, (label, suffix)
                            elif not suffix.startswith('commands-'):
                                assert pixel(rect[2]//scale-10, rect[3]//scale-10) == bytes([background])*3, (label, suffix)
                            if suffix in ('start', 'down', 'focus', 'enter') or palette:
                                for y, selected in [(196, suffix == 'start'), (270, suffix != 'start')]:
                                    shade = 255 - background if selected else background
                                    assert pixel(190, y) == bytes([shade])*3, (label, suffix, y)
                            if suffix in ('start', 'down', 'focus', 'enter', 'search', 'empty', 'restored'):
                                # In this six-row fixture each option has a solid leading edge.
                                # Test the list itself, not names repeated in the details pane.
                                count = {'search': 1, 'empty': 0}.get(suffix, 6)
                                for row in range(6):
                                    top = 180 + 70 * row
                                    edge = 255 - background if row < count else background
                                    assert pixel(13, top + 23) == bytes([edge])*3, (label, suffix, row)
                                if count:
                                    selected = 2 if suffix == 'restored' else int(suffix in ('down', 'focus', 'enter'))
                                    top = 180 + 70 * selected
                                    assert pixel(190, top + 23) == bytes([255-background])*3, (label, suffix)
                                    # Name and phase must both have foreground ink inside
                                    # the selected fill, away from edges and attention icons.
                                    for start in (top + 12, top + 35):
                                        foreground = bytes([background])*3
                                        ink = sum(pixel(x, y) == foreground
                                                  for y in range(start, start + 18)
                                                  for x in range(26, 150))
                                        assert ink >= 10, (label, suffix, start, ink)
                        return rect[2:]
                if time.monotonic() >= deadline or child.poll() is not None:
                    raise RuntimeError((label, suffix, expected, observed))
                time.sleep(.12)

        size = image('start', ['atlas', '768', 'process'] + (['running', 'no flags'] if theme else []))
        if watch:
            image('stale', ['stale', 'atlas'])
            publish(rows)
            image('fresh', ['watching', 'atlas'])
            x('key', 'Down')
            image('pending', ['birch', 'pending'])
            rows[1].update(name='cedar', history='Reordered')
            publish(rows[::-1])
            image('updated', ['cedar', 'reordered'])
            x('key', 'ctrl+f')
            x('type', 'cedar')
            image('filtered', ['cedar', 'reordered'])
            rows[1]['name'] = 'pine'
            rows[0]['name'] = 'cedar'
            publish(rows)
            image('reused', ['selection', 'available'])
            x('key', 'Down')
            image('explicit', ['cedar', '768'])
            x('key', 'Escape')
            if binary.name.endswith('tauri'):
                x('key', 'ctrl+k')
                image('guide', ['cedar', 'next open'])
                # The selected row was renamed; examples must still use the
                # original atlas UUID rather than the old holder of this name.
                check_guide(child.pid, 'cedar', 'bay plan {}', all_commands=True, ident=rows[0]['id'])
            del rows[0]
            publish(rows)
            image('removed', ['selection', 'available'])
            x('key', 'Down')
            image('reselected', ['pine', 'reordered'])
            # Neither an empty registry nor the same UUID returning later
            # authorizes a replacement selection. Up picks the last visible row.
            publish([])
            image('empty', ['selection', 'available'])
            rows[-1].update(name='willow', history='Restored')
            publish(rows)
            image('returned', ['selection', 'available', 'willow'])
            x('key', 'Up')
            image('last', ['willow', 'restored'])
            x('key', 'Down')
            rows[-1]['history'] = 'Steady'
            publish(rows)
            image('bounded', ['willow', 'steady'])
            x('key', 'ctrl+f')
            x('type', 'pine')
            image('filtered-again', ['pine', 'reordered'])
            x('key', 'ctrl+f')
            # The return check must match the row, not text in the search box.
            x('type', '--delay', '100', '! pi')
            image('attention', ['pine', 'pending', 'reordered'])
            x('key', 'ctrl+k')
            image('attention-guide', ['pine', 'next open'])
            x('type', '--delay', '60', 'broker capacity')
            image('attention-policy', ['audit', 'unresolved', 'provider'])
            if binary.name.endswith('tauri'):
                check_guide(child.pid, 'pine', 'bay policy audit --capacity --id {}', ident=rows[0]['id'])
            rows[0].update(attention=False, settings='current')
            publish(rows)
            image('attention-lost', ['selection', 'available'])
            rows[0].update(attention=True, settings='pending')
            publish(rows)
            image('attention-returned', ['selection', 'available', 'pine'])
            x('key', 'Down')
            image('attention-reselected', ['pine', 'reordered'])
            x('key', 'ctrl+f')
            x('type', '--delay', '100', '!')
            x('key', 'Down')
            image('attention-next', ['willow', 'steady'])
            x('key', 'ctrl+f')
            x('type', '--delay', '60', '!' + rows[0]['id'][:8].upper())
            image('attention-id', ['pine', 'reordered'])
            child.stdin.close()
            image('ended', ['disconnected', 'pine'])
            print(json.dumps(dict(renderer=label, watch='stale, fresh, reorder, removal, empty, return, Up/Down, EOF')), flush=True)
            return
        try:
            pss = tree_kib(child.pid)
        except PermissionError:
            pss = None
        if theme:
            assert size == device(1080, 740), (label, size)
        if live:
            import signal
            x('key', 'Down', 'ctrl+f')
            image('focus', ['birch', 'pending'])
            conf = config / 'xsettings.conf'
            conf.write_text('Net/ThemeName "HighContrastInverse"\n')
            daemon = subprocess.Popen(['xsettingsd', '-c', conf])
            try:
                for name in ('HighContrastInverse', 'HighContrast'):
                    if name == 'HighContrast':
                        conf.write_text('Net/ThemeName "HighContrast"\n')
                        daemon.send_signal(signal.SIGHUP)
                    image('live-' + name, ['birch', 'pending', 'container'], palette=name)
                    assert daemon.poll() is None
                x('type', '--delay', '100', 'cobalt')
                image('search', ['cobalt', 'microvm'])
                print(f'{label}: live inverse and return preserved selection and search focus', flush=True)
            finally:
                daemon.terminate()
                daemon.wait(timeout=3)
            return
        if scale == 1 or theme:
            x('key', 'Down')
            image('down', ['birch', 'pending', 'container'])
            if binary.name == 'bay-inspector-tauri':
                x('key', 'ctrl+k')
                image('commands', ['host command', 'birch', 'nothing runs'])
                x('type', '--delay', '100', 'history retained')
                image('commands-history', ['checkpoint', 'retained', 'bay'])
                check_guide(child.pid, 'birch', 'bay checkpoint list --id {}')
                x('key', 'Return', 'Down')
                x('type', '--delay', '100', 'zzzz')
                image('commands-empty', ['no matching commands'])
                x('key', 'Escape')
                image('commands-return', ['birch', 'pending', 'container'])
            x('key', 'ctrl+f')
            time.sleep(.45)
            if theme:
                image('focus', ['birch', 'pending'])
                x('key', 'Return')
                time.sleep(.25)
                image('enter', ['birch', 'pending', 'needs attention'])
                x('key', 'ctrl+f')
                time.sleep(.25)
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
            x('mousemove', '--window', window, *map(str, device(90, 196)), 'click', '1')
            image('pointer', ['atlas', '768'])
            if binary.name == 'bay-inspector-tauri':
                x('key', 'ctrl+k')
                x('type', '--delay', '100', 'memory')
                check_guide(child.pid, 'atlas', 'bay resources {}')
                x('key', 'Escape')
            narrow = device(660, 470)
            x('windowsize', '--sync', window, *map(str, narrow))
            image('narrow', ['atlas', 'process', 'esc'], narrow)
            x('key', 'Page_Down', 'Page_Down')
            image('history', ['beginning', 'protected'])
            x('key', 'Page_Up', 'Page_Up')
            image('overview', ['uuid', 'process'])
            if binary.name == 'bay-inspector-tauri':
                for height in (470, 380):
                    shape = device(660, height)
                    x('windowsize', '--sync', window, *map(str, shape))
                    x('key', 'ctrl+k')
                    dialog = f'commands-{height}'
                    image(dialog, ['host command', 'git and run status'], shape)
                    x('key', *(['Page_Down'] * 12))
                    image(dialog + '-end', ['configuration', 'config explain'], shape)
                    check_guide(child.pid, 'atlas', 'bay config explain --id {}', all_commands=True)
                    x('key', 'Escape')
                    wait_for_library(child.pid)
                    image('returned-end-' + str(height), ['uuid', 'process'], shape)
                    x('key', 'ctrl+k', *(['Page_Down'] * 12))
                    image(dialog + '-reopened', ['configuration', 'config explain'], shape)
                    x('key', *(['Page_Up'] * 12))
                    image(dialog + '-top', ['host command', 'git and run status'], shape)
                    x('type', '--delay', '100', 'memory')
                    check_guide(child.pid, 'atlas', 'bay resources {}')
                    x('key', 'Escape')
                    wait_for_library(child.pid)
                    image('returned-' + str(height), ['uuid', 'process'], shape)
        print(json.dumps(dict(renderer=label, mapped_ms=mapped, size=size, pss_kib=pss,
                              bytes=binary.stat().st_size, atspi_roles=accessibility(child.pid))), flush=True)
    finally:
        child.terminate()
        try:
            child.wait(5)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()


def arguments(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    drill = parser.add_mutually_exclusive_group()
    drill.add_argument('--watch', action='store_true', help='replace the selected observation and end the stream')
    drill.add_argument('--orca', action='store_true', help='require spoken selection and search focus via Orca')
    drill.add_argument('--contrast', action='store_true', help='check GTK high contrast and inverse at 1x and 2x')
    drill.add_argument('--live-contrast', action='store_true', help='switch GTK themes with xsettingsd on the private display')
    parser.add_argument('out', type=Path)
    parser.add_argument('binary', type=Path, nargs='+')
    return parser.parse_args(argv)


def main():
    if not __debug__ or os.geteuid() == 0:
        raise SystemExit("run the inspector comparison unprivileged without -O")
    arguments(sys.argv[1:])
    # Never use a preexisting session bus, credentials, home or display.
    with tempfile.TemporaryDirectory() as home:
        env = {k:os.environ[k] for k in ('PATH','LD_LIBRARY_PATH','XDG_DATA_DIRS') if k in os.environ}
        env.update(HOME=home, XDG_RUNTIME_DIR=home, LANG='C.UTF-8')
        subprocess.run(['xvfb-run','-a','-s','-screen 0 2304x1620x24 -nolisten tcp',
                        'dbus-run-session','--',sys.executable,'-IB','-c',
                        'import runpy,sys; runpy.run_path(sys.argv[1])["exercise"](sys.argv[2:])',
                        __file__, *sys.argv[1:]], check=True, env=env, timeout=120)


def exercise(argv):
    import gi
    gi.require_version('Gdk','3.0')
    from gi.repository import Gdk
    Gdk.init([])
    args = arguments(argv)
    args.out.mkdir(mode=0o700,parents=True,exist_ok=True)
    data=json.dumps(fixture()).encode()
    if args.orca:
        sample = fixture()
        for suffix in ('1', '2'):
            sample['rows'].append(dict(sample['rows'][-1], name='unavailable',
                                       id='11111111-1111-4111-8111-11111111111' + suffix))
        return screen_reader(args.binary, json.dumps(sample).encode())
    for binary in args.binary:
        malformed=subprocess.run([binary.resolve()],input=b'{',capture_output=True,timeout=5)
        assert malformed.returncode != 0
        if args.watch:
            capture(binary.resolve(), args.out, 1, data, watch=True)
        elif args.live_contrast:
            for scale in (1, 2):
                capture(binary.resolve(), args.out, scale, data, 'HighContrast', live=True)
        elif args.contrast:
            for theme in ('HighContrast', 'HighContrastInverse'):
                for scale in (1, 2):
                    capture(binary.resolve(), args.out, scale, data, theme)
        else:
            for scale in (1, 2):
                capture(binary.resolve(), args.out, scale, data)

def screen_reader(binaries, data):
    from contextlib import ExitStack
    from re import findall

    def start(stack, command, **kwargs):
        process = stack.enter_context(subprocess.Popen(command, **kwargs))
        stack.callback(process.terminate)
        return process

    log = Path.home() / 'speech.log'
    os.environ.update(GTK_A11Y='1', GSETTINGS_BACKEND='memory', LIBGL_ALWAYS_SOFTWARE='1',
                      WEBKIT_DISABLE_DMABUF_RENDERER='1', XDG_SESSION_TYPE='x11')
    with ExitStack() as stack:
        start(stack, ['openbox', '--sm-disable'])
        reader = start(stack, ['orca', '--debug', '--debug-file', str(log)])

        def expect(*words, startup=False):
            speech = ''
            deadline = time.monotonic() + 10
            while reader.poll() is None and time.monotonic() < deadline:
                if log.exists():
                    text = log.read_text(errors='replace')[offset:]
                    if startup and 'Starting Atspi main event loop' in text:
                        return
                    speech = ' '.join(findall(r"SPEECH OUTPUT: '([^']*)'", text)).lower()
                    if not startup and all(word in speech for word in words):
                        print(json.dumps(dict(renderer=binary.name, announced=words)), flush=True)
                        return
                time.sleep(.1)
            raise RuntimeError(('Orca did not announce', words, reader.poll(),
                                log.read_text(errors='replace')[-700:] if startup and log.exists() else speech[-300:]))

        offset = 0
        expect(startup=True)
        for binary in binaries:
            with ExitStack() as client, tempfile.TemporaryFile() as snapshot:
                snapshot.write(data)
                snapshot.seek(0)
                app = start(client, [binary.resolve()], stdin=snapshot)
                def x(*args):
                    return subprocess.check_output(['xdotool', *args], text=True, timeout=10).strip()
                window = x('search', '--sync', '--all', '--onlyvisible', '--pid', str(app.pid),
                           '--name', '^Bay Inspector$').splitlines()[0]
                x('windowactivate', '--sync', window)
                def verify(name, focus):
                    from gi.repository.Atspi import StateType
                    deadline = time.monotonic() + 8
                    while time.monotonic() < deadline:
                        selected, headings, fields = [], [], []
                        for node, role in accessible_nodes(app.pid):
                            if role not in ('entry', 'heading', 'list item', 'option'):
                                continue
                            states = node.get_state_set()
                            label = node.get_name() or ''
                            focused = states.contains(StateType.FOCUSED)
                            if role == 'entry' and states.contains(StateType.ENABLED) and states.contains(StateType.SENSITIVE):
                                fields.append((label, focused))
                            if role == 'heading':
                                headings.append(label)
                            if states.contains(StateType.SELECTED):
                                selected.append((label, focused))
                        if fields == [('Find a workspace by name or UUID', focus == 'search')]:
                            if name is None:
                                if not selected and headings == ['Workspaces']:
                                    return
                            elif (name in headings and len(selected) == 1
                                  and selected[0][0].startswith('Selected: ' + name + ',')
                                  and selected[0][1] == (focus == 'row')):
                                return
                        time.sleep(.1)
                    raise RuntimeError((binary.name, name, focus, fields, selected, headings))

                verify('atlas', None)
                for key, words, name, focus in [
                        ('ctrl+f', ['find a workspace'], 'atlas', 'search'),
                        ('Return', ['selected: atlas, live, running'], 'atlas', 'row'),
                        ('Down', ['selected: birch, draft, stopped, needs attention'], 'birch', 'row'),
                        ('Up', ['selected: atlas, live, running'], 'atlas', 'row'),
                        ('ctrl+f', ['find a workspace'], 'atlas', 'search')]:
                    offset = len(log.read_text(errors='replace'))
                    x('key', key)
                    expect(*words)
                    verify(name, focus)
                offset = len(log.read_text(errors='replace'))
                x('type', '--delay', '90', 'zzzz')
                expect('no matching workspaces')
                verify(None, 'search')
                offset = len(log.read_text(errors='replace'))
                x('key', '--repeat', '4', 'BackSpace')
                expect('selected: atlas, live, running')
                verify('atlas', 'search')
                for suffix in ('1', '2'):
                    ident = '11111111-1111-4111-8111-11111111111' + suffix
                    offset = len(log.read_text(errors='replace'))
                    x('key', 'ctrl+a')
                    x('type', '--delay', '15', ident)
                    expect('selected: unavailable, draft, unknown, needs attention, uuid ' + ident)
                    verify('unavailable', 'search')


if __name__=='__main__':
    main()
