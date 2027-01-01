#!/usr/bin/env python3
"""Make the .zip and the installer of one Windows target.

  packaging/windows/package.py <x86_64|i686|aarch64> BIN_DIR OUT_DIR

BIN_DIR holds wp-gui.exe and wp-cli.exe. Runs on Linux or Windows; needs makensis (Debian and
Ubuntu: apt install nsis) and cargo for the licence texts.
"""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT / "packaging/linux"))
from package import epoch, version  # noqa: E402

README = """wordexact for Windows

Start wordexact.exe; nothing has to be installed. wordexact-cli.exe works on documents from the
command line: wordexact-cli.exe --help

Help is in the program (F1) and in the folder "user". The licences are in the folder "licenses".
"""


def stage(tree: Path, bin_dir: Path) -> None:
    tree.mkdir()
    shutil.copyfile(bin_dir / "wp-gui.exe", tree / "wordexact.exe")
    shutil.copyfile(bin_dir / "wp-cli.exe", tree / "wordexact-cli.exe")
    subprocess.run([sys.executable, str(ROOT / "packaging/licenses.py"), "bundle", str(tree / "licenses")], check=True)
    (tree / "user").mkdir()
    texts = {page: f"user/{page.name}" for page in (ROOT / "docs/user").glob("*.md")}
    texts[ROOT / "packaging/release-notes.md"] = "release-notes.md"
    (tree / "README.txt").write_bytes(README.replace("\n", "\r\n").encode())
    for src, dest in texts.items():
        (tree / dest).write_bytes(src.read_bytes())


def main() -> int:
    if len(sys.argv) != 4 or sys.argv[1] not in ("x86_64", "i686", "aarch64"):
        sys.exit(__doc__)
    arch, bin_dir, out = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    ver, when = version(), epoch()
    name = f"wordexact-{ver}-windows-{arch}"
    with tempfile.TemporaryDirectory() as tmp:
        tree = Path(tmp) / name
        stage(tree, bin_dir)
        files = sorted(p for p in tree.rglob("*") if p.is_file())
        zipped = out / f"{name}.zip"
        with zipfile.ZipFile(zipped, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for f in files:
                info = zipfile.ZipInfo(f.relative_to(tmp).as_posix(), time.gmtime(when)[:6])
                info.external_attr = 0o644 << 16
                z.writestr(info, f.read_bytes(), zipfile.ZIP_DEFLATED)
        dirs = sorted((p for p in tree.rglob("*") if p.is_dir()), reverse=True)
        win = [str(f.relative_to(tree)).replace("/", "\\") for f in files]
        windirs = [str(d.relative_to(tree)).replace("/", "\\") for d in dirs]
        remove = Path(tmp) / "remove.nsh"
        remove.write_text("".join(f'Delete "$INSTDIR\\{f}"\n' for f in win)
                          + "".join(f'RMDir "$INSTDIR\\{d}"\n' for d in windirs))
        numbers = (re.findall(r"\d+", ver.split("-")[0]) + ["0"] * 4)[:4]
        setup = out / f"{name}-setup.exe"
        subprocess.run(["makensis", "-V2", f"-DVERSION={ver}", f"-DVERSION4={'.'.join(numbers)}", f"-DARCH={arch}",
                        f"-DTREE={tree}", f"-DREMOVE={remove}", f"-DOUTFILE={setup}",
                        str(ROOT / "packaging/windows/wordexact.nsi")],
                       check=True, env=dict(os.environ, SOURCE_DATE_EPOCH=str(when)))
    for f in (zipped, setup):
        print(f"{f} ({f.stat().st_size / 1048576:.1f} MiB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
