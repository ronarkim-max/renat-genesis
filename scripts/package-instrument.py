"""Create a portable zip of a built VST3 bundle with dependency notices."""

import argparse
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZIP_DEFLATED, ZipFile

ROOT = Path(__file__).resolve().parents[1]


def command(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bundle", type=Path)
    parser.add_argument("sdk", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--target", help="Rust target triple of the packaged binary")
    args = parser.parse_args()
    if not args.bundle.is_dir() or not (args.bundle / "Contents/Resources/moduleinfo.json").is_file():
        parser.error("expected a built .vst3 directory with moduleinfo.json")
    host = next(line[6:] for line in command("rustc", "-vV").splitlines() if line.startswith("host: "))
    meta = json.loads(command("cargo", "metadata", "--locked", "--offline", "--format-version", "1",
                              "--filter-platform", args.target or host))
    files = {p: p.relative_to(args.bundle.parent) for p in sorted(args.bundle.rglob("*")) if p.is_file()}
    notices = Path(args.bundle.name, "Contents", "Resources", "Licenses")
    for name in ["LICENSE.txt", "base/LICENSE.txt", "pluginterfaces/LICENSE.txt", "public.sdk/LICENSE.txt",
                 "vstgui4/LICENSE", "vstgui4/vstgui/thirdparty/rapidjson/license.txt",
                 "vstgui4/vstgui/thirdparty/miniz/LICENSE"]:
        files[args.sdk / name] = notices / "Steinberg" / name
    rust_docs = Path(command("rustc", "--print", "sysroot"), "share", "doc", "rust")
    for name in ["COPYRIGHT", "LICENSE-MIT", "LICENSE-APACHE"]:
        files[rust_docs / name] = notices / "Rust" / name
    for package in meta["packages"]:
        if package["source"] is None:
            continue
        directory = Path(package["manifest_path"]).parent
        licenses = [p for p in directory.iterdir() if p.is_file() and
                    ("LICENSE" in p.name.upper() or p.name.upper().startswith("COPYING"))]
        if not licenses:
            parser.error(f"missing license files for {package['name']}")
        for path in licenses:
            files[path] = notices / f"{package['name']}-{package['version']}" / path.name
    # Collect and check all inputs before opening the destination.
    for path in files:
        if not path.is_file():
            parser.error(f"missing {path}")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(dir=args.output.parent) as staging:
        temporary = Path(staging) / "bundle.zip"
        with ZipFile(temporary, "w", ZIP_DEFLATED, strict_timestamps=False) as archive:
            for path, name in files.items():
                archive.write(path, name.as_posix())
        # Publish only a finished archive. Preserve any concurrent or existing output.
        os.link(temporary, args.output)
    print(args.output)


if __name__ == "__main__":
    main()
