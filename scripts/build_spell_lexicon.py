#!/usr/bin/env python3
"""Build crates/wp-core/assets/spell/en_words.bin from the SCOWL word lists.

Source: Debian/Ubuntu package `scowl` 2020.12.07-2 (SCOWL, Kevin Atkinson; permissive
licence reproduced in crates/wp-core/assets/spell/LICENSE.scowl). Nothing is derived from
any Corel / WordPerfect file.

Usage:
  apt-get download scowl            # or fetch scowl_2020.12.07-2_all.deb from a Debian mirror
  python3 scripts/build_spell_lexicon.py --deb scowl_2020.12.07-2_all.deb          # (re)write
  python3 scripts/build_spell_lexicon.py --deb scowl_2020.12.07-2_all.deb --check  # verify only

Requires `dpkg-deb`. The output is deterministic.

Lists used: sizes 10-70 only. Sizes 80/95 are left out on purpose: they are full of rare words
that hide real typing errors, and size 80 carries the extra UKACD redistribution terms.
Accents are folded to ASCII (the checker folds the document side the same way).

Binary format (all integers little-endian):
  0   b"WESP"
  4   u32 word count
  8   u32 block count
  12  u32 length of the entry data
  16  block count x u32: offset in the entry data of every 16th word
  ..  entry data; words are lowercase ASCII, sorted bytewise, front coded:
        u8  shared-prefix length (0 at a block start) << 3 | tier
        u8  suffix length << 3 | forms
        suffix bytes
        if forms & 4: u8 n, then n x u32 bit masks of the uppercase letter positions
  tier:  0..7 = SCOWL size 10,20,35,40,50,55,60,70 (0 = most common; variant spellings = 7)
  forms: 1 = normal lowercase word, 2 = Capitalised (name), 4 = other exact casing (NASA, PCs)
"""
from __future__ import annotations

import argparse
import hashlib
import pathlib
import re
import struct
import subprocess
import sys
import tempfile
import unicodedata

DEB_SHA256 = "e7982d627a52b45c254e41ebbb7c937321d232988f2c8264917cc7ae793aeba0"
SIZES = [10, 20, 35, 40, 50, 55, 60, 70]
CATEGORIES = ["english", "american", "british", "british_z", "canadian", "australian"]
# Spellings SCOWL rates as equal to the main one (1) or generally acceptable (2). They are
# accepted but never preferred as suggestions. Level 3 ("may not even be correct") is left out.
VARIANTS = [
    f"{region}variant_{level}"
    for region in ("", "british_", "canadian_", "australian_")
    for level in (1, 2)
]
SUBCATEGORIES = ["words", "upper", "proper-names", "abbreviations", "contractions"]
BLOCK = 16
OUT_DIR = pathlib.Path(__file__).resolve().parent.parent / "crates/wp-core/assets/spell"


def fold(word: str) -> str:
    decomposed = unicodedata.normalize("NFD", word)
    return "".join(c for c in decomposed if not unicodedata.combining(c))


def collect(lists: pathlib.Path) -> dict[str, list]:
    """lowercase key -> [tier, forms, set of uppercase masks]"""
    words: dict[str, list] = {}

    def add(raw: str, tier: int) -> None:
        word = fold(raw.strip()).rstrip(".")
        # Possessives are handled by rule in the checker.
        if word.endswith("'s") and raw not in KEEP_S:
            return
        if not re.fullmatch(r"[A-Za-z]+(?:'[A-Za-z]+)*'?", word) or not 2 <= len(word) <= 31:
            return
        key = word.lower()
        entry = words.setdefault(key, [tier, 0, set()])
        entry[0] = min(entry[0], tier)
        if word == key:
            entry[1] |= 1
        elif word == key[0].upper() + key[1:]:
            entry[1] |= 2
        else:
            entry[1] |= 4
            entry[2].add(sum(1 << i for i, c in enumerate(word) if c.isupper()))

    for tier, size in enumerate(SIZES):
        for category in CATEGORIES + VARIANTS:
            for sub in SUBCATEGORIES:
                path = lists / f"{category}-{sub}.{size}"
                if path.is_file():
                    for line in path.read_text(encoding="utf-8").splitlines():
                        add(line, 7 if category in VARIANTS else tier)
    for line in (lists / "special-roman-numerals.35").read_text(encoding="utf-8").splitlines():
        add(line, 7)
        add(line.lower(), 7)
    for word in EXTRA_WORDS:
        add(word, 7)
    return words


# Terms written for wordexact that SCOWL (sizes 10-70) lacks: product, font and computing
# words, the second halves of common Latin phrases, and correct words that look like a typing
# error of a more common one.
EXTRA_WORDS = """
WordPerfect wordperfect Wordexact wordexact PerfectScript QuickCorrect QuickMark QuickMenu QuickStyle
QuickTip Corel Novell Arial Helvetica Ghostscript FreeType macOS LLVM ANSI WinAnsi JSON json RTF rtf
CSV csv SVG svg PNG png JPG jpg EPS eps RGB SMTP HTTPS https URI WPG wpg WPD wpd WCM wcm AFM TFM XOR
addin autocomplete autocorrect autofill barcode barcodes bezier blockquote charset charsets clipart codec
codecs config configs dropdown dropdowns favicon filesystem filesystems fullscreen goto grayscale
gridline gridlines hyperlinked iframe listbox mailmerge middleware multiline multipage mutex namespace
namespaces navbar newline newlines nonbreaking param params pixmap plaintext polyline pragma preload
printf readme recalc repo repos scrollbar scrollbars statusbar stderr stdout strikethrough struct structs
stylesheet stylesheets subdocument subdocuments submenu submenus textbox tokenizer tooltip tooltips
unmerge untrusted validator validators viewport whacky wooly wordcount http html www url
cetera facto posteriori priori situ utero vitro vivo
dedicatee dedicatees delegatee delegatees galant interrogatee interrogatees lettres luminaire luminaires
patrial patrials persecutee persecutees reagin reagins releasee releasees relocatee relocatees saidst
secretaire secretaires sheepherder sheepherders sheepherding vaccinee vaccinees
""".split()

# Contractions that look like possessives but have no noun stem of their own.
KEEP_S = {"it's", "that's", "let's", "what's", "here's", "there's", "where's", "how's"}


def encode(words: dict[str, list]) -> bytes:
    keys = sorted(words)
    offsets, data, prev = [], bytearray(), ""
    for i, key in enumerate(keys):
        if i % BLOCK == 0:
            offsets.append(len(data))
            prev = ""
        shared = 0
        while shared < min(len(prev), len(key)) and prev[shared] == key[shared]:
            shared += 1
        tier, forms, masks = words[key]
        suffix = key[shared:].encode("ascii")
        data += bytes([shared << 3 | tier, len(suffix) << 3 | forms]) + suffix
        if forms & 4:
            data.append(len(masks))
            for mask in sorted(masks):
                data += struct.pack("<I", mask)
        prev = key
    header = b"WESP" + struct.pack("<III", len(keys), len(offsets), len(data))
    return header + struct.pack(f"<{len(offsets)}I", *offsets) + bytes(data)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--deb", type=pathlib.Path, required=True)
    ap.add_argument("--check", action="store_true", help="compare with the committed files only")
    args = ap.parse_args()

    digest = hashlib.sha256(args.deb.read_bytes()).hexdigest()
    if digest != DEB_SHA256:
        print(f"error: {args.deb} has sha256 {digest}, expected {DEB_SHA256}", file=sys.stderr)
        return 1
    with tempfile.TemporaryDirectory() as tmp:
        subprocess.run(["dpkg-deb", "-x", str(args.deb), tmp], check=True)
        root = pathlib.Path(tmp)
        words = collect(root / "usr/share/dict/scowl")
        outputs = {
            "en_words.bin": encode(words),
            "LICENSE.scowl": (root / "usr/share/doc/scowl/copyright").read_bytes(),
        }
    ok = True
    for name, blob in outputs.items():
        path = OUT_DIR / name
        if args.check:
            same = path.is_file() and path.read_bytes() == blob
            ok &= same
            print(f"{'ok' if same else 'DIFFERS'}: {name}")
        else:
            OUT_DIR.mkdir(parents=True, exist_ok=True)
            path.write_bytes(blob)
            print(f"wrote {path} ({len(blob)} bytes)")
    print(f"{len(words)} words, sha256 {hashlib.sha256(outputs['en_words.bin']).hexdigest()}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
