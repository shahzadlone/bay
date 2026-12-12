"""Drive both documented open routes from a private Herdr, never a direct-open fallback."""
import os
import shlex
import time

from lab import pin, require


def install_picker(l, source):
    require(source.is_file() and os.access(source, os.X_OK),
            f'missing executable standalone Session Map: {source}; build/install it separately and pass --session-map /absolute/path/to/session-map')
    picker, sha = pin(source.resolve(), l.root/'session-map', executable=True)
    l.note('picker-binary', source=str(source.resolve()), sha256=sha)
    return picker


def create_map(l, picker, project):
    l.cmd([picker, 'init'])
    group = l.cmd([picker, 'add', 'group', 'Work']).stdout.strip()
    entry = l.cmd([picker, 'add', '--parent', group, 'bay', 'Defra DB', project]).stdout.strip()
    l.note('map-entry', project=project, group=group, entry=entry)
    return entry


def launch(l, project, cwd, program):
    pane = l.pane(project, attach=False)
    # Herdr's interactive shell can reset PATH. Session Map must discover precisely
    # this run's pinned Bay, not a workstation install or an argv-recording shim.
    argv = ['env', 'PATH='+str(l.root)+':'+l.env['PATH'], 'BAY_HOME='+str(l.stores[l.registry]), str(program)]
    l.launch_time[pane] = time.monotonic()
    l.cmd([*l.herd, 'pane', 'run', pane, 'cd '+shlex.quote(str(cwd))+' && exec '+shlex.join(argv)])
    return pane


def folder_open(l, project):
    return launch(l, project, l.root/'folders'/project/'nested', l.bin)


def editor(l, project, pane):
    # Open a second guest tmux window in the already attached terminal. The real
    # host pane now sends input to Vim; :wq returns it to the original agent.
    path = '/work/repo/README.md'
    first = l.guest(project, 'head', '-n1', path).strip()
    require(first and first != 'MAPPED-V1', 'unexpected public README first line')
    l.guest(project, 'tmux', '-S', '/home/dev/.bay/tmux.sock', 'new-window', '-c', '/work/repo', '--', 'vim', 'README.md')
    l.screen(pane, 'folder-vim-before', first)
    l.keys(pane, ',', 'v')
    l.screen(pane, 'folder-vim-after', 'MAPPED-V1')
    l.keys(pane, 'Escape'); l.send(pane, ':wq')
    l.screen(pane, 'folder-back-in-omp', 'qwen')
    require(l.guest(project, 'head', '-n1', path).strip() == 'MAPPED-V1', 'Vim did not save the reviewed mapping to the public README')


def select_leaf(l, project, picker, entry):
    pane = launch(l, project, l.root, picker)
    l.screen(pane, 'picker-tree', '[+] Work')
    l.keys(pane, 'l', 'j')
    # Wait for the highlighted leaf itself, not its name anywhere in the tree.
    # Also check its opaque ID; no `session-map open` or `bay open` here.
    row = '>   [BAY '+project+' · stopped] Defra DB'
    l.screen(pane, 'picker-selected', row)
    require('ID '+entry in (l.evidence/'picker-selected.screen.txt').read_text(), 'picker selected the wrong map entry')
    l.note('picker-selection', project=project, entry=entry, row=row, pane=pane)
    return pane


def picker_open(l, project, picker, entry):
    pane = select_leaf(l, project, picker, entry)
    l.keys(pane, 'Enter')
    # A `bay exec` witness can itself boot a cold guest. Require the handoff to
    # paint the agent in *this pane* before allowing any such independent probe.
    l.screen(pane, 'picker-in-guest', 'qwen', 60)
    return pane
