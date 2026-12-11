#!/usr/bin/env python3
"""Attach via a real controlling PTY, resize it, inspect the guest's actual tty."""
import fcntl
import os
import pty
import select
import signal
import struct
import sys
import termios
import time

msb,root=sys.argv[1:]
env={'TERM':'xterm-256color','HOME':root+'/h','MSB_HOME':root+'/m','TMPDIR':root+'/tmp','PATH':'/usr/bin:/bin'}
pid,fd=pty.fork()
if pid==0:
    os.execve(msb,[msb,'--local','exec','--tty','test','--','/usr/local/bin/bay-guest','attach'],env)

def geometry(rows,cols):
    fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack('HHHH',rows,cols,0,0))

def expect(needle):
    data=bytearray();deadline=time.monotonic()+5
    while needle not in data:
        left=deadline-time.monotonic()
        if left<=0 or not select.select([fd],[],[],left)[0]:
            raise RuntimeError(f'guest PTY did not show {needle!r}: {bytes(data[-2000:])!r}')
        data.extend(os.read(fd,32768))
try:
    geometry(27,91)
    expect(b'BAY_VISIBLE_ENTRY')
    geometry(35,109)
    # Tmux uses a status row, so assert the actual column count, not a guessed height.
    os.write(fd,b'for i in $(seq 1 80);do z=$(stty size);case "$z" in *" 109") break;;esac;sleep .025;done; printf "geometry=<%s> term=<%s>\\n" "$z" "$TERM"\r')
    expect(b'109> term=<tmux')
    os.write(fd,b'\x02d')
finally:
    os.close(fd)
    try: os.kill(pid,signal.SIGHUP)
    except ProcessLookupError: pass
    os.waitpid(pid,0)
