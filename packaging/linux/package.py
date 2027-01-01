#!/usr/bin/env python3
"""Make the .deb and the .tar.gz of one Linux target from the programs build.sh made.

  packaging/linux/package.py <x86_64|i686|aarch64|armv7> BIN_DIR OUT_DIR

Needs dpkg-deb, and cargo for the licence texts. The same input gives the same bytes: every file
gets the date of the last commit (or SOURCE_DATE_EPOCH).
"""

from __future__ import annotations

import datetime
import gzip
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
DATA = Path(__file__).resolve().parent / "data"
DEB_ARCH = {"x86_64": "amd64", "i686": "i386", "aarch64": "arm64", "armv7": "armhf"}
# The Debian package of every library the programs may load (check_elf.sh keeps others out).
LIBS = {
    "libX11.so.6": "libx11-6", "libXext.so.6": "libxext6", "libXft.so.2": "libxft2",
    "libXinerama.so.1": "libxinerama1", "libXcursor.so.1": "libxcursor1", "libXrender.so.1": "libxrender1",
    "libXfixes.so.3": "libxfixes3", "libfontconfig.so.1": "libfontconfig1", "libfreetype.so.6": "libfreetype6",
    "libgcc_s.so.1": "libgcc-s1", "libz.so.1": "zlib1g",
}


def version() -> str:
    text = (ROOT / "Cargo.toml").read_text()
    return re.search(r'^\[workspace\.package\][^\[]*?^version = "([^"]+)"', text, re.M | re.S)[1]


def epoch() -> int:
    if "SOURCE_DATE_EPOCH" in os.environ:
        return int(os.environ["SOURCE_DATE_EPOCH"])
    return int(subprocess.check_output(["git", "log", "-1", "--format=%ct"], cwd=ROOT))


def depends(programs: list[Path]) -> str:
    found, glibc = set(), (0,)
    for p in programs:
        head = subprocess.check_output(["readelf", "-Wd", "--dyn-syms", str(p)], text=True)
        for lib in re.findall(r"\(NEEDED\).*\[(.*?)\]", head):
            if lib in LIBS:
                found.add(LIBS[lib])
            elif not re.match(r"(ld-linux.*|lib(c|m|dl|rt|pthread))\.so", lib):
                sys.exit(f"{p}: no Debian package known for {lib}")
        glibc = max([glibc, *(tuple(map(int, v.split("."))) for v in re.findall(r"GLIBC_(\d+\.\d+)", head))])
    return ", ".join([f"libc6 (>= {'.'.join(map(str, glibc))})", *sorted(found)])


def stage(root: Path, bin_dir: Path, ver: str, when: int) -> None:
    """The tree below /usr, the same in both packages."""
    day = datetime.datetime.fromtimestamp(when, datetime.timezone.utc).strftime("%Y-%m-%d")

    def put(src: Path, dest: str, mode: int = 0o644) -> None:
        out = root / dest
        out.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src, out)
        out.chmod(mode)

    put(bin_dir / "wp-gui", "bin/wordexact", 0o755)
    put(bin_dir / "wp-cli", "bin/wordexact-cli", 0o755)
    put(DATA / "wordexact.desktop", "share/applications/wordexact.desktop")
    put(DATA / "wordexact.xml", "share/mime/packages/wordexact.xml")
    for s in (16, 24, 32, 48, 64, 128, 256):
        put(ROOT / f"packaging/icons/wordexact-{s}.png", f"share/icons/hicolor/{s}x{s}/apps/wordexact.png")
    put(ROOT / "packaging/icons/wordexact.svg", "share/icons/hicolor/scalable/apps/wordexact.svg")
    for name, dest in (("io.github.skgsara.wordexact.metainfo.xml", "share/metainfo/"),
                       ("wordexact.1", "share/man/man1/"), ("wordexact-cli.1", "share/man/man1/")):
        text = (DATA / name).read_text().replace("@VERSION@", ver).replace("@DATE@", day)
        out = root / dest / name
        out.parent.mkdir(parents=True, exist_ok=True)
        if name.endswith(".1"):
            out.with_name(name + ".gz").write_bytes(gzip.compress(text.encode(), 9, mtime=0))
        else:
            out.write_text(text)
    doc = root / "share/doc/wordexact"
    subprocess.run([sys.executable, str(ROOT / "packaging/licenses.py"), "bundle", str(doc / "licenses")], check=True)
    for page in sorted((ROOT / "docs/user").glob("*.md")):
        put(page, f"share/doc/wordexact/user/{page.name}")
    put(ROOT / "packaging/release-notes.md", "share/doc/wordexact/release-notes.md")
    (doc / "copyright").write_text(
        "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\n"
        "Upstream-Name: wordexact\nSource: https://github.com/skgsara/wordexact\n\n"
        "Files: *\nCopyright: 2026-2027 The wordexact contributors\nLicense: Expat or Apache-2.0\n"
        " The full texts, and those of the libraries, fonts and word list inside the programs,\n"
        " are in the directory licenses/ beside this file.\n")


def normalize(root: Path, when: int) -> None:
    for p in [root, *root.rglob("*")]:
        if p.is_dir():
            p.chmod(0o755)
        os.utime(p, (when, when))


def make_deb(tree: Path, arch: str, ver: str, when: int, out: Path) -> Path:
    deb_ver = ver.replace("-", "~", 1)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "pkg"
        shutil.copytree(tree, root / "usr")
        stamp = datetime.datetime.fromtimestamp(when, datetime.timezone.utc).strftime("%a, %d %b %Y %H:%M:%S +0000")
        maintainer = "The wordexact contributors <noreply@github.com>"
        changelog = root / "usr/share/doc/wordexact/changelog.gz"
        changelog.write_bytes(gzip.compress(
            (f"wordexact ({deb_ver}) unstable; urgency=medium\n\n  * See release-notes.md.\n\n"
             f" -- {maintainer}  {stamp}\n").encode(), 9, mtime=0))
        changelog.chmod(0o644)
        size = sum((f.stat().st_size + 1023) // 1024 for f in root.rglob("*") if f.is_file())
        control = root / "DEBIAN/control"
        control.parent.mkdir()
        control.write_text(
            f"Package: wordexact\nVersion: {deb_ver}\nArchitecture: {DEB_ARCH[arch]}\nMaintainer: {maintainer}\n"
            f"Installed-Size: {size}\nDepends: {depends([tree / 'bin/wordexact', tree / 'bin/wordexact-cli'])}\n"
            "Recommends: cups-client, fonts-dejavu-core, xdg-utils\nSection: editors\nPriority: optional\n"
            "Homepage: https://github.com/skgsara/wordexact\n"
            "Description: word processor for WordPerfect documents\n"
            " Reads and writes the files of WordPerfect 6 to 8 and imports older ones. Menus,\n"
            " keys and the Reveal Codes pane follow WordPerfect 8.1 for Linux. An independent\n"
            " program, written without any code of the original.\n")
        normalize(root, when)
        deb = out / f"wordexact_{deb_ver}_{DEB_ARCH[arch]}.deb"
        # xz: every dpkg that is still in use reads it.
        subprocess.run(["dpkg-deb", "--root-owner-group", "-Zxz", "--build", str(root), str(deb)], check=True,
                       env=dict(os.environ, SOURCE_DATE_EPOCH=str(when)))
        return deb


def make_tar(tree: Path, arch: str, ver: str, when: int, out: Path) -> Path:
    name = f"wordexact-{ver}-linux-{arch}"
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / name
        shutil.copytree(tree, root)
        shutil.copyfile(DATA / "install.sh", root / "install.sh")
        (root / "install.sh").chmod(0o755)
        shutil.copyfile(DATA / "README.txt", root / "README.txt")
        normalize(root, when)
        tar = out / f"{name}.tar.gz"

        def clean(info: tarfile.TarInfo) -> tarfile.TarInfo:
            info.uid = info.gid = 0
            info.uname = info.gname = "root"
            return info

        with open(tar, "wb") as f, gzip.GzipFile("", "wb", 9, f, mtime=when) as gz, \
                tarfile.open(fileobj=gz, mode="w") as t:
            for p in [root, *sorted(root.rglob("*"))]:
                t.add(p, str(p.relative_to(tmp)), recursive=False, filter=clean)
        return tar


def main() -> int:
    if len(sys.argv) != 4 or sys.argv[1] not in DEB_ARCH:
        sys.exit(__doc__)
    os.umask(0o022)
    arch, bin_dir, out = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
    out.mkdir(parents=True, exist_ok=True)
    ver, when = version(), epoch()
    with tempfile.TemporaryDirectory() as tmp:
        tree = Path(tmp) / "usr"
        stage(tree, bin_dir, ver, when)
        for f in (make_deb(tree, arch, ver, when, out), make_tar(tree, arch, ver, when, out)):
            print(f"{f} ({f.stat().st_size / 1048576:.1f} MiB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
