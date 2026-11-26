"""Capture the real Linux VST3 editor on a private X11 display with a window manager.

Requires xprop, xwininfo and ImageMagick. --library exercises the native species
browser with XTest and saves the six additional selected program views.
"""
import argparse
import ctypes
import ctypes.util
import os
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
import time


PROGRAMS = ('duet', 'alloy-strike', 'grain-veil', 'rift-bass', 'feedback-bloom',
            'prism-lead', 'tidal-choir')
SIZE = (1040, 672)


def click(display_id, window, dx, dy):
    # Use the real X server origin, including the window manager's decoration.
    info = subprocess.check_output(['xwininfo', '-id', window], text=True)
    x = int(re.search(r'Absolute upper-left X:\s+(-?\d+)', info)[1]) + dx
    y = int(re.search(r'Absolute upper-left Y:\s+(-?\d+)', info)[1]) + dy
    display, x11, xtst = display_id
    xtst.XTestFakeMotionEvent(display, -1, x, y, 0)
    xtst.XTestFakeButtonEvent(display, 1, 1, 0)
    xtst.XTestFakeButtonEvent(display, 1, 0, 0)
    x11.XSync(display, False)


def open_pointer():
    x11 = ctypes.CDLL(ctypes.util.find_library('X11'))
    xtst = ctypes.CDLL(ctypes.util.find_library('Xtst'))
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
    x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
    xtst.XTestFakeMotionEvent.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int,
                                           ctypes.c_int, ctypes.c_ulong]
    xtst.XTestFakeButtonEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int,
                                          ctypes.c_ulong]
    d = x11.XOpenDisplay(None)
    if not d:
        raise RuntimeError('XOpenDisplay failed')
    return d, x11, xtst


def capture_selection(host, window, stage, dest, index):
    # Sample the solid fill away from the text. Confirm which library row is active.
    x, y = 29, 136 + index * 56
    for _ in range(30):
        if host.poll() is not None:
            raise RuntimeError(f'editorhost exited with status {host.returncode}')
        subprocess.run(['import', '-silent', '-window', window, stage], check=True, timeout=5)
        info = subprocess.check_output(['identify', '-format', '%w %h %k', stage], text=True)
        w, h, colors = map(int, info.split())
        color = subprocess.check_output(['convert', stage, '-crop', f'1x1+{x}+{y}',
                                         '+repage', '-depth', '8', 'RGB:-'])
        if (w, h) == SIZE and colors > 500 and color == bytes([206, 240, 111]):
            os.link(stage, dest)
            print(f'{PROGRAMS[index]} {w} × {h}, {colors} colors')
            return
        time.sleep(.15)
    raise RuntimeError(f'{PROGRAMS[index]} did not paint its selected library row')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('host', type=Path)
    parser.add_argument('bundle', type=Path)
    parser.add_argument('capture', type=Path)
    parser.add_argument('--library', type=Path, help='save all six additional program views')
    args = parser.parse_args()
    subprocess.run(['xprop', '-root', '-f', '_XEMBED_INFO', '32c',
                    '-set', '_XEMBED_INFO', '0'], check=True)
    args.capture.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=args.capture.parent) as temp:
        host = subprocess.Popen([args.host.resolve(), '--componentHandler', args.bundle.resolve()])
        display = None
        try:
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                if host.poll() is not None:
                    raise RuntimeError(f'editorhost exited during startup with status {host.returncode}')
                tree = subprocess.check_output(['xwininfo', '-root', '-tree'], text=True)
                editor = re.search(r'(0x[0-9a-fA-F]+) "Editor"', tree)
                if editor:
                    break
                time.sleep(.15)
            else:
                raise RuntimeError('timed out waiting for the editor window')
            capture_selection(host, editor[1], Path(temp) / 'duet.png', args.capture, 0)
            if args.library:
                args.library.mkdir(parents=True, exist_ok=True)
                display = open_pointer()
                for index, name in enumerate(PROGRAMS[1:], 1):
                    click(display, editor[1], 96, 144 + index * 56)
                    time.sleep(.35)
                    capture_selection(host, editor[1], Path(temp) / f'{name}.png',
                                      args.library / f'{name}.png', index)
                # Start a new generation on Tidal Choir and adopt it into the
                # embedded slot. Undo must bring the original program back.
                click(display, editor[1], 82, 621)
                time.sleep(1.8)
                click(display, editor[1], 82, 621)
                time.sleep(.5)
                capture_selection(host, editor[1], Path(temp) / 'adopt.png',
                                  args.library / 'adopted.png', 1)
                click(display, editor[1], 184, 621)
                time.sleep(.5)
                capture_selection(host, editor[1], Path(temp) / 'undo.png',
                                  args.library / 'undo.png', 6)
        finally:
            if display:
                display[1].XCloseDisplay(display[0])
            if host.poll() is None:
                host.terminate()
                host.wait(timeout=5)


if __name__ == '__main__':
    main()
