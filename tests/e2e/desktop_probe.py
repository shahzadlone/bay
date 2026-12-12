"""Host-only Wayland display.sync round trip. No windows, input, outputs or registry enumeration."""
import ctypes
import json
import signal
import time


def main():
    wl = ctypes.CDLL('libwayland-client.so.0')
    wl.wl_display_connect.argtypes = [ctypes.c_char_p]
    wl.wl_display_connect.restype = ctypes.c_void_p
    wl.wl_display_roundtrip.argtypes = [ctypes.c_void_p]
    wl.wl_display_disconnect.argtypes = [ctypes.c_void_p]
    signal.alarm(2)
    display = wl.wl_display_connect(None)
    if not display:
        raise SystemExit('no connection to a Wayland compositor')
    try:
        while True:
            signal.alarm(2)
            start = time.monotonic()
            if wl.wl_display_roundtrip(display) < 0:
                raise SystemExit('compositor disconnected')
            signal.alarm(0)
            print(json.dumps({'at':start, 'roundtrip_ms':round((time.monotonic()-start)*1000, 3)}), flush=True)
            time.sleep(1)
    finally:
        wl.wl_display_disconnect(display)


if __name__ == '__main__': main()
