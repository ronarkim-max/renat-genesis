"""Check that the official Linux editorhost actually paints an embedded editor.

Run on a private X11 display with a window manager. Takes explicit editorhost,
.vst3 directory and new PNG paths. Requires xprop, xwininfo and ImageMagick.
"""
import argparse
import os
from pathlib import Path
import re
import subprocess
from tempfile import TemporaryDirectory
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('host', type=Path)
    parser.add_argument('bundle', type=Path)
    parser.add_argument('capture', type=Path)
    args = parser.parse_args()
    # The official editorhost expects the XEmbed atom to exist on startup.
    subprocess.run(['xprop', '-root', '-f', '_XEMBED_INFO', '32c',
                    '-set', '_XEMBED_INFO', '0'], check=True)
    args.capture.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=args.capture.parent) as stage:
        image = Path(stage) / 'editor.png'
        host = subprocess.Popen([args.host.resolve(), '--componentHandler', args.bundle.resolve()])
        try:
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                if host.poll() is not None:
                    raise RuntimeError(f'editorhost exited during startup with status {host.returncode}')
                tree = subprocess.check_output(['xwininfo', '-root', '-tree'], text=True)
                editor = re.search(r'(0x[0-9a-fA-F]+) "Editor"', tree)
                if editor:
                    subprocess.run(['import', '-silent', '-window', editor[1], image],
                                   check=True, timeout=5)
                    info = subprocess.check_output(['identify', '-format', '%w %h %k', image],
                                                   text=True)
                    width, height, colors = map(int, info.split())
                    if (width, height) == (828, 496) and colors > 500:
                        os.link(image, args.capture)
                        print(f'editorhost drew {width} × {height}, {colors} colors')
                        return
                time.sleep(.15)
            raise RuntimeError('timed out waiting for the editor to paint')
        finally:
            if host.poll() is None:
                host.terminate()
                host.wait(timeout=5)


if __name__ == '__main__':
    main()
