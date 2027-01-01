#!/usr/bin/env python3
"""Fetch, deduplicate, and version-filter real-world WordPerfect (<= 8.1) files.

All downloaded assets live strictly inside the gitignored `reference/corpus/` tree.
Uses Python 3 standard library only (plus `curl` and `7z` CLI tools when needed).
"""

from __future__ import annotations

import argparse
import concurrent.futures
import gzip
import hashlib
import html
import io
import json
import os
import pathlib
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
import zlib
from typing import Dict, List, Optional, Tuple

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
CORPUS_DIR = REPO_ROOT / "reference" / "corpus"
RAW_DIR = CORPUS_DIR / "raw"
FILTERED_DIR = CORPUS_DIR / "filtered"
MANIFEST_PATH = CORPUS_DIR / "manifest.json"

WPC_MAGIC = b"\xffWPC"
OLE_MAGIC = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"
WP_EXTENSIONS = (".wpd", ".wp", ".wp5", ".wp6", ".wp7", ".wpt")

# Observed in calibration: WP 6.0 has minor=0, WP 6.1/7.0/8.x have minor=1 (bare) or 2 (OLE).
# Calibration mode prints every unique 0x5E payload so the cutoff can be verified empirically.
DEFAULT_MAX_WP_VERSION = 8

CLEAN_SOURCE_PREFIXES = ("govdocs1:", "openpreserve_opf", "apache_tika", "libreoffice_core")
FORBIDDEN_RELEASE_SOURCES = ("wp81_local",)
RELEASE_REPO = "skgsara/wordexact"
DEFAULT_RELEASE_TAG = "corpus-v1"
DEFAULT_RELEASE_ASSET = "wpd-corpus-v1.tar.gz"
DEFAULT_RELEASE_SHA256 = "4f2b7db70595d516d4681dbb22bf865dc76f5a37dd0adb3eba02ecb44672e45d"


def is_clean_source(src: str) -> bool:
    return src.startswith(CLEAN_SOURCE_PREFIXES)


def safe_name(name: str) -> str:
    base = os.path.basename(name.replace("\\", "/"))
    cleaned = re.sub(r"[^A-Za-z0-9._-]+", "_", base).strip("._")
    return cleaned[:80] if cleaned else "doc.wpd"


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


# ---------------------------------------------------------------------------
# Minimal stdlib OLE2 / CFB reader to extract `PerfectOffice_MAIN`
# ---------------------------------------------------------------------------


def extract_ole_stream(data: bytes, target_name: str = "PerfectOffice_MAIN") -> Optional[bytes]:
    if len(data) < 512 or data[:8] != OLE_MAGIC:
        return None
    try:
        sector_shift = struct.unpack_from("<H", data, 30)[0]
        mini_sector_shift = struct.unpack_from("<H", data, 32)[0]
        if sector_shift not in (9, 12) or mini_sector_shift > 12:
            return None
        sector_size = 1 << sector_shift
        mini_sector_size = 1 << mini_sector_shift
        num_fat_sectors = struct.unpack_from("<I", data, 44)[0]
        first_dir_sector = struct.unpack_from("<I", data, 48)[0]
        mini_cutoff = struct.unpack_from("<I", data, 56)[0]
        first_minifat_sector = struct.unpack_from("<I", data, 60)[0]
        num_minifat_sectors = struct.unpack_from("<I", data, 64)[0]
        first_difat_sector = struct.unpack_from("<I", data, 68)[0]
        num_difat_sectors = struct.unpack_from("<I", data, 72)[0]

        def sec_off(sid: int) -> int:
            return 512 + sid * sector_size

        def read_sec(sid: int) -> bytes:
            off = sec_off(sid)
            if off < 0 or off + sector_size > len(data):
                return b""
            return data[off : off + sector_size]

        difat = list(struct.unpack_from("<109I", data, 76))
        dif_sid = first_difat_sector
        seen_dif = set()
        entries_per_sec = sector_size // 4
        while dif_sid < 0xFFFFFFFA and len(seen_dif) < max(num_difat_sectors, 1) + 4:
            if dif_sid in seen_dif:
                break
            seen_dif.add(dif_sid)
            buf = read_sec(dif_sid)
            if len(buf) < sector_size:
                break
            vals = struct.unpack_from(f"<{entries_per_sec}I", buf, 0)
            difat.extend(vals[:-1])
            dif_sid = vals[-1]

        fat: List[int] = []
        for fsid in difat[:num_fat_sectors]:
            if fsid >= 0xFFFFFFFA:
                break
            buf = read_sec(fsid)
            if len(buf) < sector_size:
                break
            fat.extend(struct.unpack_from(f"<{entries_per_sec}I", buf, 0))

        def read_chain(start_sid: int, max_bytes: Optional[int] = None) -> bytes:
            out = bytearray()
            sid = start_sid
            seen = set()
            while sid < 0xFFFFFFFA and sid < len(fat) and sid not in seen:
                seen.add(sid)
                chunk = read_sec(sid)
                if not chunk:
                    break
                out.extend(chunk)
                if max_bytes is not None and len(out) >= max_bytes:
                    return bytes(out[:max_bytes])
                sid = fat[sid]
            return bytes(out if max_bytes is None else out[:max_bytes])

        dir_bytes = read_chain(first_dir_sector)
        entries = []
        for off in range(0, len(dir_bytes) - 127, 128):
            name_len = struct.unpack_from("<H", dir_bytes, off + 64)[0]
            obj_type = dir_bytes[off + 66]
            if obj_type == 0 or name_len < 2 or name_len > 64:
                entries.append(None)
                continue
            raw_name = dir_bytes[off : off + name_len - 2]
            name = raw_name.decode("utf-16le", "replace")
            start_sid = struct.unpack_from("<I", dir_bytes, off + 116)[0]
            stream_size = struct.unpack_from("<Q", dir_bytes, off + 120)[0]
            if sector_shift == 9:
                stream_size &= 0xFFFFFFFF
            entries.append((name, obj_type, start_sid, stream_size))

        root = next((e for e in entries if e and e[1] == 5), None)
        target = next(
            (e for e in entries if e and e[1] == 2 and e[0].lower() == target_name.lower()),
            None,
        )
        if not target:
            return None
        _, _, start_sid, stream_size = target
        if stream_size == 0 or stream_size > 100 * 1024 * 1024:
            return None

        if stream_size < mini_cutoff and root is not None:
            mini_stream = read_chain(root[2], root[3])
            minifat_bytes = read_chain(first_minifat_sector)
            minifat = list(
                struct.unpack_from(f"<{len(minifat_bytes) // 4}I", minifat_bytes, 0)
            )
            out = bytearray()
            msid = start_sid
            seen = set()
            while msid < 0xFFFFFFFA and msid < len(minifat) and msid not in seen:
                seen.add(msid)
                moff = msid * mini_sector_size
                if moff + mini_sector_size > len(mini_stream):
                    break
                out.extend(mini_stream[moff : moff + mini_sector_size])
                if len(out) >= stream_size:
                    break
                msid = minifat[msid]
            return bytes(out[:stream_size])
        return read_chain(start_sid, stream_size)
    except Exception:
        return None


# ---------------------------------------------------------------------------
# WP version & 0x5E Prefix TimeStamp classifier
# ---------------------------------------------------------------------------


def parse_prefix_timestamp_info(stream: bytes, idx_ptr: int) -> Dict[str, object]:
    info: Dict[str, object] = {
        "has_0x5e": False,
        "ext_hdr_tag": None,
        "num_packets": 0,
        "ts_hex": None,
        "wp_version_u32_off8": None,
        "wp_version_u16_off8": None,
        "wp_build_u32_off4": None,
        "wp_ver_hi_byte": None,
        "wp_ver_lo_byte": None,
        "printer_hint": None,
        "packet_types": [],
    }
    if len(stream) >= 20 and idx_ptr >= 20:
        info["ext_hdr_tag"] = struct.unpack_from("<I", stream, 16)[0]
    if idx_ptr < 16 or idx_ptr + 14 > len(stream):
        return info
    try:
        _, _, num_idx = struct.unpack_from("<BBH", stream, idx_ptr)
        info["num_packets"] = max(0, num_idx - 1)
        if idx_ptr + num_idx * 14 > len(stream):
            return info
        ptypes = []
        for slot in range(1, num_idx):
            off = idx_ptr + slot * 14
            fl, ptype, _, _, dsize, doff = struct.unpack_from("<BBHHII", stream, off)
            if dsize == 0 or doff + dsize > len(stream):
                continue
            ptypes.append(f"0x{ptype:02x}")
            pdata = stream[doff : doff + dsize]
            if ptype == 0x5E and not info["has_0x5e"]:
                info["has_0x5e"] = True
                info["ts_hex"] = pdata.hex()
                if len(pdata) >= 12:
                    info["wp_build_u32_off4"] = struct.unpack_from("<I", pdata, 4)[0]
                    info["wp_version_u32_off8"] = struct.unpack_from("<I", pdata, 8)[0]
                    info["wp_version_u16_off8"] = struct.unpack_from("<H", pdata, 8)[0]
                    info["wp_ver_lo_byte"] = pdata[8]
                    info["wp_ver_hi_byte"] = pdata[9]
            elif ptype == 0x23 and info["printer_hint"] is None:
                # Extract printable ASCII fragment (e.g. .prs filename or WP version clues).
                m = re.search(rb"[A-Za-z0-9_.\-]{3,40}\.prs", pdata, re.I)
                if m:
                    info["printer_hint"] = m.group(0).decode("ascii", "replace")
        info["packet_types"] = sorted(set(ptypes))
    except Exception:
        pass
    return info


def infer_wp_major_from_0x5e(ts_info: Dict[str, object]) -> Optional[int]:
    """Return WordPerfect product major version (8, 9, 10, ..., 13=X3, ..., 19=X9).

    Empirically verified across 75 real 0x5E Prefix TimeStamp packets (12 bytes):
      [0..4]   DOS date/time (u32 LE; low u16 = time, high u16 = date)
      [4..8]   WP build number (u32 LE)
      [8..10]  WP minor version (u16 LE, observed 0)
      [10..12] WP major version (u16 LE: 8=WP8, 9=WP9, 10=WP10, ..., 19=X9)
    """
    if not ts_info.get("has_0x5e"):
        return None
    raw_hex = ts_info.get("ts_hex")
    if not isinstance(raw_hex, str) or len(raw_hex) < 24:
        return None
    pdata = bytes.fromhex(raw_hex)
    major = struct.unpack_from("<H", pdata, 10)[0]
    if 1 <= major <= 30:
        return major
    return None


def classify_file(
    data: bytes,
    orig_name: str,
    sources: List[str],
    max_wp_version: int = DEFAULT_MAX_WP_VERSION,
) -> Dict[str, object]:
    is_ole = len(data) >= 8 and data[:8] == OLE_MAGIC
    is_fuzz = any(
        s.startswith(("libreoffice_cve", "libwpd_fuzz")) or "CVE-" in orig_name or "EDB-" in orig_name
        for s in sources
    )
    is_known_wp_corpus = any(
        s.startswith(("libreoffice_core", "openpreserve", "apache_tika", "libwpd_fuzz"))
        for s in sources
    )

    stream = extract_ole_stream(data, "PerfectOffice_MAIN") if is_ole else data
    if is_ole and stream is None:
        return {
            "decision": "reject",
            "reason": "ole_without_perfectoffice_main",
            "bucket": "rejected_non_wp",
            "is_ole": True,
        }

    if stream is not None and len(stream) >= 16 and stream[:4] == WPC_MAGIC:
        doc_ptr = struct.unpack_from("<I", stream, 4)[0]
        prod, ftype, major, minor = stream[8], stream[9], stream[10], stream[11]
        enc_key = struct.unpack_from("<H", stream, 12)[0]
        idx_ptr = struct.unpack_from("<H", stream, 14)[0]
        meta: Dict[str, object] = {
            "is_ole": is_ole,
            "doc_ptr": doc_ptr,
            "product_type": prod,
            "file_type": ftype,
            "major_version": major,
            "minor_version": minor,
            "encryption_key": enc_key,
            "index_area_ptr": idx_ptr,
            "is_fuzz_regression": is_fuzz,
        }

        if prod != 1:
            return {**meta, "decision": "reject", "reason": f"product_type={prod}", "bucket": "rejected_non_wp"}

        if ftype == 0x2C:
            return {**meta, "decision": "keep", "reason": "wp_mac_2_3", "bucket": "wp42_and_mac"}

        if ftype != 10:
            return {**meta, "decision": "reject", "reason": f"file_type={ftype}", "bucket": "rejected_non_wp"}

        # WP 5.x
        if major == 0 and minor == 0:
            bucket = "encrypted" if enc_key != 0 else "wp50"
            return {**meta, "decision": "keep", "reason": "wp50", "bucket": bucket}
        if major == 0 and minor == 1:
            bucket = "encrypted" if enc_key != 0 else "wp51"
            return {**meta, "decision": "keep", "reason": "wp51", "bucket": bucket}

        # WP 6.0
        if major == 2 and minor == 0:
            bucket = "encrypted" if enc_key != 0 else "wp60"
            return {**meta, "decision": "keep", "reason": "wp60", "bucket": bucket}

        # WP 6.1 - X9+ (both bare minor=1 and OLE minor=2)
        if major == 2 and minor in (1, 2):
            ts_info = parse_prefix_timestamp_info(stream, idx_ptr)
            meta["ts_info"] = ts_info
            inferred_ver = infer_wp_major_from_0x5e(ts_info)
            meta["inferred_wp_version"] = inferred_ver
            if inferred_ver is not None and inferred_ver > max_wp_version:
                return {
                    **meta,
                    "decision": "reject",
                    "reason": f"wp_version_{inferred_ver}_gt_{max_wp_version}",
                    "bucket": "rejected_wp9_plus",
                }
            if enc_key != 0:
                return {**meta, "decision": "keep", "reason": "encrypted_wp61_81", "bucket": "encrypted"}
            if is_ole:
                return {**meta, "decision": "keep", "reason": "wp7_8_ole", "bucket": "wp7_8_ole"}
            return {**meta, "decision": "keep", "reason": "wp61_81_bare", "bucket": "wp61_81_bare"}

        # Accept CVE/fuzz entries with weird versions from LibreOffice regression dir? No, keep strict <=8.1 unless flagged.
        return {
            **meta,
            "decision": "reject",
            "reason": f"unsupported_version_{major}.{minor}",
            "bucket": "rejected_non_wp",
        }

    # Non-WPC, non-OLE: reject obvious HTML/PDF/ZIP/text error pages.
    head = data[:32]
    if (
        head.startswith((b"<!DOC", b"<html", b"<HTML", b"%PDF", b"PK\x03\x04", b"\x1f\x8b", b"GIF8", b"\x89PNG"))
        or len(data) < 16
    ):
        return {"decision": "reject", "reason": "non_wp_magic", "bucket": "rejected_non_wp", "is_ole": False}

    # Known WP 4.2 / Mac 1.x files from verified open-source corpora.
    if is_known_wp_corpus and orig_name.lower().endswith((".wp", ".wpd", ".doc")):
        return {
            "decision": "keep",
            "reason": "legacy_wp42_or_mac1_from_verified_corpus",
            "bucket": "wp42_and_mac",
            "is_ole": False,
            "is_fuzz_regression": is_fuzz,
        }

    return {"decision": "reject", "reason": "unknown_non_wpc", "bucket": "rejected_non_wp", "is_ole": False}


# ---------------------------------------------------------------------------
# Collectors
# ---------------------------------------------------------------------------


def download_url(url: str, dest: pathlib.Path, use_curl: bool = False, timeout: int = 30) -> bool:
    dest.parent.mkdir(parents=True, exist_ok=True)
    if dest.exists() and dest.stat().st_size > 0:
        return True
    try:
        if use_curl:
            res = subprocess.run(
                ["curl", "-fSL", "-A", "curl/8.5.0", "--max-time", str(timeout), "-o", str(dest), url],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
            if res.returncode != 0 or not dest.exists() or dest.stat().st_size == 0:
                if dest.exists():
                    dest.unlink()
                return False
            return True
        req = urllib.request.Request(url, headers={"User-Agent": "wordexact-corpus/0.1"})
        with urllib.request.urlopen(req, timeout=timeout) as r:
            body = r.read()
        dest.write_bytes(body)
        return len(body) > 0
    except Exception as e:
        print(f"  [warn] failed to fetch {url}: {e}", file=sys.stderr)
        if dest.exists():
            dest.unlink()
        return False


def collect_github_corpora(
    candidates: List[Tuple[str, str, pathlib.Path]],
    include_cve: bool = True,
) -> None:
    print("[1/6] Fetching GitHub open-source corpora (LibreOffice, OPF/openpreserve, Apache Tika)...")
    gh_files = [
        # LibreOffice/core writerperfect
        ("libreoffice_core", "https://raw.githubusercontent.com/LibreOffice/core/master/writerperfect/qa/unit/data/writer/libwpd/pass/WP1.wpd", "lo/WP1.wpd"),
        ("libreoffice_core", "https://raw.githubusercontent.com/LibreOffice/core/master/writerperfect/qa/unit/data/writer/libwpd/pass/WP3.wpd", "lo/WP3.wpd"),
        ("libreoffice_core", "https://raw.githubusercontent.com/LibreOffice/core/master/writerperfect/qa/unit/data/writer/libwpd/pass/WP4.wp", "lo/WP4.wp"),
        ("libreoffice_core", "https://raw.githubusercontent.com/LibreOffice/core/master/writerperfect/qa/unit/data/writer/libwpd/pass/WP5.wp", "lo/WP5.wp"),
        ("libreoffice_core", "https://raw.githubusercontent.com/LibreOffice/core/master/writerperfect/qa/unit/data/writer/libwpd/pass/WP6.wpd", "lo/WP6.wpd"),
        ("libreoffice_cve", "https://raw.githubusercontent.com/LibreOffice/core/master/writerperfect/qa/unit/data/writer/libwpd/pass/CVE-2007-1735-1.wpd", "lo/CVE-2007-1735-1.wpd"),
        ("libreoffice_cve", "https://raw.githubusercontent.com/LibreOffice/core/master/writerperfect/qa/unit/data/writer/libwpd/pass/CVE-2015-1759-1.wpd", "lo/CVE-2015-1759-1.wpd"),
        ("libreoffice_cve", "https://raw.githubusercontent.com/LibreOffice/core/master/writerperfect/qa/unit/data/writer/libwpd/pass/CVE-2015-1760-1.wpd", "lo/CVE-2015-1760-1.wpd"),
        ("libreoffice_cve", "https://raw.githubusercontent.com/LibreOffice/core/master/writerperfect/qa/unit/data/writer/libwpd/pass/CVE-2015-1760-2.wpd", "lo/CVE-2015-1760-2.wpd"),
        ("libreoffice_cve", "https://raw.githubusercontent.com/LibreOffice/core/master/writerperfect/qa/unit/data/writer/libwpd/pass/EDB-14344-1.wpd", "lo/EDB-14344-1.wpd"),
        # openpreserve/format-corpus (includes OPF TOPOPREC.WPD)
        ("openpreserve_opf", "https://raw.githubusercontent.com/openpreserve/format-corpus/master/office/wordprocessing/WordPerfect6/TOPOPREC.WPD", "opf/TOPOPREC.WPD"),
        ("openpreserve_opf", "https://raw.githubusercontent.com/openpreserve/format-corpus/master/office/wordprocessing/WordPerfect6/testWordPerfect_6_61.wpd", "opf/testWordPerfect_6_61.wpd"),
        ("openpreserve_opf", "https://raw.githubusercontent.com/openpreserve/format-corpus/master/office/wordprocessing/WordPerfect51/testWordPerfect_51_52.doc", "opf/testWordPerfect_51_52.doc"),
        ("openpreserve_opf", "https://raw.githubusercontent.com/openpreserve/format-corpus/master/office/wordprocessing/WordPerfect50/testWordPerfect_50.doc", "opf/testWordPerfect_50.doc"),
        ("openpreserve_opf", "https://raw.githubusercontent.com/openpreserve/format-corpus/master/office/wordprocessing/WordPerfect42/testWordPerfect_42.doc", "opf/testWordPerfect_42.doc"),
        # apache/tika
        ("apache_tika", "https://raw.githubusercontent.com/apache/tika/main/tika-parsers/tika-parsers-standard/tika-parsers-standard-modules/tika-parser-miscoffice-module/src/test/resources/test-documents/testWordPerfect.wpd", "tika/testWordPerfect.wpd"),
        ("apache_tika", "https://raw.githubusercontent.com/apache/tika/main/tika-parsers/tika-parsers-standard/tika-parsers-standard-modules/tika-parser-miscoffice-module/src/test/resources/test-documents/testWordPerfect_5_0.wp", "tika/testWordPerfect_5_0.wp"),
        ("apache_tika", "https://raw.githubusercontent.com/apache/tika/main/tika-parsers/tika-parsers-standard/tika-parsers-standard-modules/tika-parser-miscoffice-module/src/test/resources/test-documents/testWordPerfect_5_1.wp", "tika/testWordPerfect_5_1.wp"),
        ("apache_tika", "https://raw.githubusercontent.com/apache/tika/main/tika-parsers/tika-parsers-standard/tika-parsers-standard-modules/tika-parser-miscoffice-module/src/test/resources/test-documents/testWordPerfect_42.doc", "tika/testWordPerfect_42.doc"),
    ]
    if not include_cve:
        gh_files = [entry for entry in gh_files if entry[0] != "libreoffice_cve"]
    ok = 0
    for src, url, rel in gh_files:
        dest = RAW_DIR / "github" / rel
        if download_url(url, dest):
            candidates.append((src, os.path.basename(rel), dest))
            ok += 1
    print(f"  GitHub files ready: {ok}/{len(gh_files)}")


def collect_libwpd_fuzz_corpus(candidates: List[Tuple[str, str, pathlib.Path]]) -> None:
    print("[3/6] Fetching SourceForge libwpd OSS-Fuzz seed corpus...")
    zip_path = RAW_DIR / "libwpd_fuzz" / "wpdfuzzer_seed_corpus.zip"
    extract_dir = RAW_DIR / "libwpd_fuzz" / "extracted"
    url = "https://sourceforge.net/projects/libwpd/files/corpus/wpdfuzzer_seed_corpus.zip/download"
    if not download_url(url, zip_path, use_curl=True, timeout=60):
        print("  [warn] could not download libwpd seed corpus")
        return
    if not extract_dir.exists() or not any(extract_dir.iterdir()):
        extract_dir.mkdir(parents=True, exist_ok=True)
        try:
            with zipfile.ZipFile(zip_path) as zf:
                zf.extractall(extract_dir)
        except Exception as e:
            print(f"  [warn] failed to unzip libwpd seed corpus: {e}")
            return
    count = 0
    for p in sorted(extract_dir.rglob("*")):
        if p.is_file():
            candidates.append(("libwpd_fuzz", p.name, p))
            count += 1
    print(f"  libwpd seed corpus files ready: {count}")


def _http_range(url: str, start: int, end: int, timeout: int = 20) -> bytes:
    req = urllib.request.Request(
        url,
        headers={"Range": f"bytes={start}-{end}", "User-Agent": "wordexact-corpus/0.1"},
    )
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return r.read()


def _scan_govdocs_shard(
    shard: int,
    out_dir: pathlib.Path,
) -> Tuple[int, List[Tuple[str, str, pathlib.Path]], Optional[str]]:
    url = f"https://digitalcorpora.s3.amazonaws.com/corpora/files/govdocs1/zipfiles/{shard:03d}.zip"
    backoffs = (0.5, 1.5)
    last_err: Optional[str] = None
    for attempt in range(len(backoffs) + 1):
        found: List[Tuple[str, str, pathlib.Path]] = []
        try:
            req = urllib.request.Request(url, method="HEAD", headers={"User-Agent": "wordexact-corpus/0.1"})
            with urllib.request.urlopen(req, timeout=15) as r:
                size = int(r.headers["Content-Length"])
            tail_len = min(size, 262144)
            tail = _http_range(url, size - tail_len, size - 1)
            eocd = tail.rfind(b"PK\x05\x06")
            if eocd < 0 or eocd + 22 > len(tail):
                return shard, found, None
            cd_size, cd_off = struct.unpack_from("<II", tail, eocd + 12)
            if cd_size == 0xFFFFFFFF or cd_off == 0xFFFFFFFF:
                return shard, found, None
            cd = _http_range(url, cd_off, cd_off + cd_size - 1)
            pos = 0
            while pos + 46 <= len(cd) and cd[pos : pos + 4] == b"PK\x01\x02":
                method = struct.unpack_from("<H", cd, pos + 10)[0]
                comp_sz, uncomp_sz = struct.unpack_from("<II", cd, pos + 20)
                nlen, elen, clen = struct.unpack_from("<HHH", cd, pos + 28)
                lhdr_off = struct.unpack_from("<I", cd, pos + 42)[0]
                name = cd[pos + 46 : pos + 46 + nlen].decode("utf-8", "replace")
                pos += 46 + nlen + elen + clen
                if not name.lower().endswith(WP_EXTENSIONS):
                    continue
                if comp_sz > 20 * 1024 * 1024 or uncomp_sz > 25 * 1024 * 1024:
                    continue
                if lhdr_off == 0xFFFFFFFF:
                    continue
                dest = out_dir / f"{shard:03d}_{safe_name(name)}"
                if not dest.exists():
                    lhdr = _http_range(url, lhdr_off, lhdr_off + 29)
                    if len(lhdr) < 30 or lhdr[:4] != b"PK\x03\x04":
                        continue
                    lnlen, lelen = struct.unpack_from("<HH", lhdr, 26)
                    data_start = lhdr_off + 30 + lnlen + lelen
                    if comp_sz == 0:
                        payload = b""
                    else:
                        raw_comp = _http_range(url, data_start, data_start + comp_sz - 1, timeout=30)
                        if method == 0:
                            payload = raw_comp
                        elif method == 8:
                            payload = zlib.decompress(raw_comp, -zlib.MAX_WBITS)
                        else:
                            continue
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    dest.write_bytes(payload)
                found.append((f"govdocs1:{shard:03d}", os.path.basename(name), dest))
            return shard, found, None
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return shard, [], None
            last_err = f"HTTP {e.code}"
        except Exception as e:
            last_err = f"{type(e).__name__}: {e}"
        if attempt < len(backoffs):
            time.sleep(backoffs[attempt])
    return shard, [], last_err


def collect_govdocs1(candidates: List[Tuple[str, str, pathlib.Path]], num_shards: int) -> None:
    if num_shards <= 0:
        print("[2/6] Skipping govdocs1 (--govdocs-shards=0)")
        return
    print(f"[2/6] Scanning {num_shards} DigitalCorpora govdocs1 shards via HTTP Range...")
    out_dir = RAW_DIR / "govdocs1"
    out_dir.mkdir(parents=True, exist_ok=True)
    cache_marker = out_dir / f".scanned_{num_shards}"
    if cache_marker.exists():
        cached: List[Tuple[int, str, str, pathlib.Path]] = []
        for p in sorted(out_dir.iterdir()):
            if p.is_file() and not p.name.startswith("."):
                m = re.match(r"^(\d{3})_(.+)$", p.name)
                if m:
                    shard_idx = int(m.group(1))
                    if shard_idx < num_shards:
                        cached.append((shard_idx, m.group(2), f"govdocs1:{m.group(1)}", p))
                else:
                    cached.append((0, p.name, "govdocs1", p))
        cached.sort(key=lambda item: (item[0], item[1]))
        for _, orig_name, src, p in cached:
            candidates.append((src, orig_name, p))
        print(f"  govdocs1 cached files ready: {len(cached)}")
        return

    found_by_shard: Dict[int, List[Tuple[str, str, pathlib.Path]]] = {}
    failed: Dict[int, str] = {}
    done = 0
    with concurrent.futures.ThreadPoolExecutor(max_workers=16) as ex:
        futs = [ex.submit(_scan_govdocs_shard, s, out_dir) for s in range(num_shards)]
        for fut in concurrent.futures.as_completed(futs):
            shard, items, err = fut.result()
            done += 1
            if err is not None:
                failed[shard] = err
            elif items:
                found_by_shard[shard] = items
            if done % 100 == 0 or done == num_shards:
                so_far = sum(len(v) for v in found_by_shard.values())
                print(
                    f"  progress: {done}/{num_shards} shards scanned, {so_far} WP files found, {len(failed)} failed",
                    flush=True,
                )

    if failed:
        print(f"  retrying {len(failed)} failed shards sequentially...", flush=True)
        still_failed: Dict[int, str] = {}
        for shard in sorted(failed):
            _, items, err = _scan_govdocs_shard(shard, out_dir)
            if err is not None:
                still_failed[shard] = err
            elif items:
                found_by_shard[shard] = items
        failed = still_failed

    all_items: List[Tuple[int, str, str, pathlib.Path]] = []
    for shard, items in found_by_shard.items():
        for src, orig_name, p in items:
            all_items.append((shard, orig_name, src, p))
    all_items.sort(key=lambda item: (item[0], item[1]))
    for _, orig_name, src, p in all_items:
        candidates.append((src, orig_name, p))

    if not failed:
        cache_marker.write_text(f"scanned {num_shards} shards, found {len(all_items)} files\n")
    else:
        sample = ", ".join(f"{s:03d} ({failed[s]})" for s in sorted(failed)[:10])
        print(f"  [warn] {len(failed)} shards failed after retry (cache marker not written): {sample}", flush=True)
    print(f"  govdocs1 files extracted: {len(all_items)} (failed shards: {len(failed)})")


def collect_archive_isos(candidates: List[Tuple[str, str, pathlib.Path]]) -> None:
    print("[4/6] Fetching Internet Archive Legal Forms CD-ROM ISOs...")
    isos = [
        ("archive:top-50_202603", "https://archive.org/download/top-50_202603/TOP50.iso", "TOP50.iso"),
        ("archive:301-legal-forms", "https://archive.org/download/301-legal-forms/301%20Legal%20Forms.iso", "301_Legal_Forms.iso"),
    ]
    base = RAW_DIR / "archive"
    total = 0
    for src, url, fname in isos:
        iso_path = base / fname
        ext_dir = base / f"extracted_{pathlib.Path(fname).stem}"
        if not ext_dir.exists():
            if not download_url(url, iso_path, use_curl=True, timeout=180):
                print(f"  [warn] skipped {fname}")
                continue
            try:
                listing = subprocess.check_output(["7z", "l", "-ba", "-slt", str(iso_path)], text=True, stderr=subprocess.DEVNULL)
                paths = []
                for line in listing.splitlines():
                    if line.startswith("Path = "):
                        p = line[7:]
                        if p.lower().endswith((".wpd", ".wp", ".wp5", ".wp6", ".wpt", ".zip")):
                            paths.append(p)
                ext_dir.mkdir(parents=True, exist_ok=True)
                wp_direct = [p for p in paths if not p.lower().endswith(".zip")]
                zips = [p for p in paths if p.lower().endswith(".zip")]
                print(f"  {fname}: {len(wp_direct)} direct WP files, {len(zips)} zip archives")
                for p in wp_direct:
                    subprocess.run(["7z", "e", "-y", f"-o{ext_dir}", str(iso_path), p], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                # Inspect inner zips safely (only extract WP-extension entries).
                if zips:
                    tmp_z = base / "_tmp_zips"
                    tmp_z.mkdir(parents=True, exist_ok=True)
                    for zp in zips[:30]:
                        subprocess.run(["7z", "e", "-y", f"-o{tmp_z}", str(iso_path), zp], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                    for zfile in tmp_z.glob("*.zip"):
                        try:
                            with zipfile.ZipFile(zfile) as zf:
                                for member in zf.namelist():
                                    if member.lower().endswith((".wpd", ".wp", ".wp5", ".wp6", ".wpt")):
                                        target = ext_dir / f"{zfile.stem}_{safe_name(member)}"
                                        target.write_bytes(zf.read(member))
                        except Exception:
                            pass
                    shutil.rmtree(tmp_z, ignore_errors=True)
            except Exception as e:
                print(f"  [warn] failed inspecting {fname}: {e}")
                continue
        for p in sorted(ext_dir.rglob("*")):
            if p.is_file() and p.name.lower().endswith((".wpd", ".wp", ".wp5", ".wp6", ".wpt")):
                candidates.append((src, p.name, p))
                total += 1
    print(f"  archive.org files extracted: {total}")


def collect_web_pages(candidates: List[Tuple[str, str, pathlib.Path]]) -> None:
    print("[5/6] Best-effort probe of public .gov/.edu pages for direct .wpd links...")
    pages = [
        ("gov:moeb.uscourts.gov", "https://www.moeb.uscourts.gov/chapter-15-local-forms"),
        ("edu:faui.uchicago.edu", "https://faui.uchicago.edu/"),
    ]
    out_dir = RAW_DIR / "web"
    total = 0
    for src, page_url in pages:
        try:
            req = urllib.request.Request(page_url, headers={"User-Agent": "Mozilla/5.0 (wordexact-corpus)"})
            with urllib.request.urlopen(req, timeout=15) as r:
                body = r.read(200_000).decode("utf-8", "replace")
            links = set()
            for m in re.finditer(r'href=["\']([^"\']+\.(?:wpd|wp5|wp6))["\']', body, re.I):
                full = urllib.parse.urljoin(page_url, html.unescape(m.group(1)))
                links.add(full)
            print(f"  {page_url}: {len(links)} direct .wpd links")
            for link in sorted(links)[:25]:
                dest = out_dir / f"{safe_name(urllib.parse.urlparse(page_url).netloc)}_{safe_name(link)}"
                if download_url(link, dest, timeout=20):
                    candidates.append((src, os.path.basename(urllib.parse.urlparse(link).path), dest))
                    total += 1
        except Exception as e:
            print(f"  [skip] {page_url}: {e}")
    print(f"  web files downloaded: {total}")


def collect_local_wp81(candidates: List[Tuple[str, str, pathlib.Path]]) -> None:
    print("[6/6] Indexing local WP 8.1 reference samples (if present)...")
    wp8 = REPO_ROOT / "reference" / "wp81" / "usr" / "lib" / "wp8"
    if not wp8.exists():
        print("  reference/wp81 not present; skipping")
        return
    files = []
    lic = wp8 / "wpbin" / "license.wpd"
    if lic.is_file():
        files.append(lic)
    samples = wp8 / "samples"
    if samples.is_dir():
        for p in sorted(samples.iterdir()):
            if p.is_file() and not p.name.lower().endswith(".wpg"):
                files.append(p)
    for p in files:
        candidates.append(("wp81_local", p.name, p))
    print(f"  local WP 8.1 files indexed: {len(files)}")


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def _tar_add_bytes(tf: tarfile.TarFile, arcname: str, data: bytes) -> None:
    ti = tarfile.TarInfo(name=arcname)
    ti.size = len(data)
    ti.uid = 0
    ti.gid = 0
    ti.uname = ""
    ti.gname = ""
    ti.mtime = 0
    ti.mode = 0o644
    tf.addfile(ti, io.BytesIO(data))


def package_release(
    stage_dir: pathlib.Path,
    entries: List[Dict[str, object]],
    max_wp_version: int,
    release_tag: str,
    asset_name: str,
) -> int:
    stage_dir.mkdir(parents=True, exist_ok=True)

    release_entries: List[Dict[str, object]] = []
    bucket_counts: Dict[str, int] = {}
    source_counts: Dict[str, int] = {}
    total_bytes = 0

    for item in sorted(entries, key=lambda e: str(e["sha256"])):
        if item.get("decision") != "keep" or not item.get("filtered_path"):
            continue
        raw_sources = item.get("sources")
        if not isinstance(raw_sources, list):
            continue
        if any(s in FORBIDDEN_RELEASE_SOURCES for s in raw_sources):
            continue
        clean_sources = [s for s in raw_sources if isinstance(s, str) and is_clean_source(s)]
        if not clean_sources:
            continue

        # Defense-in-depth provenance assertions.
        assert not any(s == "wp81_local" or s.startswith("libwpd_fuzz") for s in clean_sources)

        digest = str(item["sha256"])
        bucket = str(item["bucket"])
        orig_name = str(item["orig_name"])
        rel_filtered = f"filtered/{bucket}/{digest[:12]}_{safe_name(orig_name)}"
        manifest_filtered = f"reference/corpus/{rel_filtered}"

        src_file = REPO_ROOT / str(item["filtered_path"])
        if not src_file.is_file():
            print(f"Error: expected filtered file missing: {src_file}", file=sys.stderr)
            return 1

        clean_item = {k: v for k, v in item.items() if k != "raw_path"}
        clean_item["sources"] = clean_sources
        clean_item["is_fuzz_regression"] = False
        clean_item["filtered_path"] = manifest_filtered
        clean_item["_src_file"] = src_file
        clean_item["_arcname"] = rel_filtered
        release_entries.append(clean_item)

        bucket_counts[bucket] = bucket_counts.get(bucket, 0) + 1
        total_bytes += int(item["size"])
        grouped_sources = {
            "govdocs1" if s.startswith("govdocs1:") else s
            for s in clean_sources
        }
        for gs in grouped_sources:
            source_counts[gs] = source_counts.get(gs, 0) + 1

    # Prepare manifest JSON (without internal keys).
    archive_items: List[Tuple[str, pathlib.Path]] = []
    manifest_entries: List[Dict[str, object]] = []
    for clean_item in release_entries:
        src_file = clean_item.pop("_src_file")
        arcname = clean_item.pop("_arcname")
        assert isinstance(src_file, pathlib.Path) and isinstance(arcname, str)
        archive_items.append((arcname, src_file))
        manifest_entries.append(clean_item)

    release_manifest = {
        "release_tag": release_tag,
        "max_wp_version": max_wp_version,
        "total_files": len(manifest_entries),
        "total_bytes": total_bytes,
        "bucket_counts": dict(sorted(bucket_counts.items())),
        "source_counts": dict(sorted(source_counts.items())),
        "entries": manifest_entries,
    }
    manifest_bytes = (json.dumps(release_manifest, indent=2) + "\n").encode("utf-8")
    manifest_out = stage_dir / "manifest.json"
    manifest_out.write_bytes(manifest_bytes)

    bucket_lines = "\n".join(f"| `{k}` | {v} |" for k, v in sorted(bucket_counts.items()))
    source_lines = "\n".join(f"| `{k}` | {v} |" for k, v in sorted(source_counts.items()))
    provenance_text = f"""# WordPerfect <= 8.1 Test Corpus Provenance ({release_tag})

This release bundle contains real-world WordPerfect documents filtered to **WP <= 8.1** using:
- WPC header version (`WP 4.2/Mac`, `WP 5.0`, `WP 5.1`, `WP 6.0`, `WP 6.1-8.1`), and
- Packet Type `0x5E` (12-byte Prefix TimeStamp) `wp_major` field at bytes `10..12` (`u16` LE `<= {max_wp_version}`).

## Summary

- **Release tag:** `{release_tag}`
- **Total unique files (SHA-256):** {len(manifest_entries)}
- **Total uncompressed size:** {total_bytes:,} bytes ({total_bytes / (1024 * 1024):.2f} MiB)

### Files by Bucket

| Bucket | Count |
| --- | ---: |
{bucket_lines}

### Files by Upstream Source

| Source | Count |
| --- | ---: |
{source_lines}

## Upstream Sources & License Basis

1. **DigitalCorpora `govdocs1`** (`https://digitalcorpora.org/corpora/file-corpora/files/`, shards `000..999`):
   U.S. federal government `.gov` documents (public domain, 17 U.S.C. § 105), except five circulars of the
   International Maritime Organization: `318893.wp`, `044846.wp`, `318904.wp`, `321055.wp` and `466804.wp`.
   These are copyright International Maritime Organization and not in the public domain.
2. **`openpreserve/format-corpus`** (OPF):
   CC0 1.0 Universal (`https://github.com/openpreserve/format-corpus`).
3. **`apache/tika`**:
   Apache License 2.0 (`https://github.com/apache/tika`).
4. **`LibreOffice/core`** (`writerperfect/qa/unit/data/writer/libwpd/pass/`):
   Mozilla Public License 2.0 (`https://github.com/LibreOffice/core`).

## Excluded Material

- **ZERO** proprietary Corel WordPerfect 8.1 files (`wp81_local` — ISOs, `.deb`s, `xwp`, fonts, samples, or `license.wpd`).
- **ZERO** unverified SourceForge `libwpd_fuzz` seed archive files.
- **ZERO** `libreoffice_cve` malformed CVE/EDB exploit regression inputs.
"""
    provenance_bytes = provenance_text.encode("utf-8")
    provenance_out = stage_dir / "PROVENANCE.md"
    provenance_out.write_bytes(provenance_bytes)

    # Build deterministic .tar.gz archive (mtime=0 on both gzip header and every tar member).
    members: List[Tuple[str, Optional[pathlib.Path], Optional[bytes]]] = [
        ("PROVENANCE.md", None, provenance_bytes),
        ("manifest.json", None, manifest_bytes),
    ]
    for arcname, src_file in archive_items:
        members.append((arcname, src_file, None))
    members.sort(key=lambda m: m[0])

    tarball_out = stage_dir / asset_name
    with tarball_out.open("wb") as raw_fh:
        with gzip.GzipFile(filename="", mode="wb", fileobj=raw_fh, mtime=0, compresslevel=9) as gz_fh:
            with tarfile.open(fileobj=gz_fh, mode="w", format=tarfile.PAX_FORMAT) as tf:
                for arcname, src_file, inline_bytes in members:
                    if inline_bytes is not None:
                        _tar_add_bytes(tf, arcname, inline_bytes)
                    else:
                        assert src_file is not None
                        _tar_add_bytes(tf, arcname, src_file.read_bytes())

    tarball_sha = sha256_file(tarball_out)
    manifest_sha = sha256_file(manifest_out)
    provenance_sha = sha256_file(provenance_out)
    sums_text = (
        f"{tarball_sha}  {asset_name}\n"
        f"{manifest_sha}  manifest.json\n"
        f"{provenance_sha}  PROVENANCE.md\n"
    )
    (stage_dir / "SHA256SUMS").write_text(sums_text)

    comp_size = tarball_out.stat().st_size
    print(f"\n=== Release Bundle Staged ({release_tag}) ===")
    print(f"  Tarball:      {tarball_out}")
    print(f"  Compressed:   {comp_size:,} bytes ({comp_size / (1024 * 1024):.2f} MiB)")
    print(f"  Uncompressed: {total_bytes:,} bytes ({total_bytes / (1024 * 1024):.2f} MiB)")
    print(f"  Files:        {len(manifest_entries)}")
    print(f"  SHA-256:      {tarball_sha}")
    return 0


def _validate_tar_member_name(name: str) -> Optional[str]:
    norm = name.replace("\\", "/")
    while norm.startswith("./"):
        norm = norm[2:]
    norm = norm.rstrip("/")
    if not norm or norm == ".":
        return None
    if norm.startswith("/") or ".." in pathlib.PurePosixPath(norm).parts:
        raise ValueError(f"unsafe archive path: {name!r}")
    if norm in ("manifest.json", "PROVENANCE.md", "filtered") or norm.startswith("filtered/"):
        return norm
    raise ValueError(f"unexpected archive path outside allowed layout: {name!r}")


def fetch_from_release(
    tag: str,
    asset_name: str,
    expected_sha256: Optional[str],
    verify: bool,
) -> int:
    if verify:
        if expected_sha256:
            target_sha = expected_sha256.strip().lower()
        elif tag == DEFAULT_RELEASE_TAG and DEFAULT_RELEASE_SHA256:
            target_sha = DEFAULT_RELEASE_SHA256.strip().lower()
        else:
            print(
                f"Error: no pinned SHA-256 for release {tag!r}. Pass --release-sha256 <hex> or --no-verify-sha256.",
                file=sys.stderr,
            )
            return 1
    else:
        target_sha = ""

    dest_dir = RAW_DIR / "release" / tag
    dest_dir.mkdir(parents=True, exist_ok=True)
    archive_path = dest_dir / asset_name
    part_path = dest_dir / f"{asset_name}.part"
    url = f"https://github.com/{RELEASE_REPO}/releases/download/{tag}/{asset_name}"

    reuse = False
    if archive_path.is_file() and archive_path.stat().st_size > 0:
        if verify:
            if sha256_file(archive_path) == target_sha:
                print(f"Reusing verified cached archive: {archive_path}")
                reuse = True
        else:
            print(f"Reusing cached archive (verification disabled): {archive_path}")
            reuse = True

    if not reuse:
        print(f"Downloading {url} ...")
        req = urllib.request.Request(url, headers={"User-Agent": "wordexact-corpus/0.1"})
        try:
            with urllib.request.urlopen(req, timeout=120) as resp, part_path.open("wb") as out:
                while True:
                    chunk = resp.read(65536)
                    if not chunk:
                        break
                    out.write(chunk)
            part_path.replace(archive_path)
        except Exception as e:
            if part_path.exists():
                part_path.unlink()
            print(f"Error: failed to download {url}: {e}", file=sys.stderr)
            return 1

    actual_sha = sha256_file(archive_path)
    if verify and actual_sha != target_sha:
        archive_path.unlink(missing_ok=True)
        print(
            f"Error: SHA-256 mismatch for {asset_name}:\n  expected: {target_sha}\n  actual:   {actual_sha}",
            file=sys.stderr,
        )
        return 1
    print(f"Archive SHA-256 verified: {actual_sha}" if verify else f"Archive SHA-256 (unverified): {actual_sha}")

    # Validate every member before modifying reference/corpus/filtered.
    try:
        with tarfile.open(archive_path, mode="r:gz") as tf:
            members = tf.getmembers()
            validated: List[Tuple[tarfile.TarInfo, str]] = []
            for m in members:
                if not (m.isfile() or m.isdir()):
                    raise ValueError(f"unsupported non-file/non-dir tar member: {m.name!r}")
                norm = _validate_tar_member_name(m.name)
                if norm is not None:
                    validated.append((m, norm))

            if FILTERED_DIR.exists():
                shutil.rmtree(FILTERED_DIR)
            FILTERED_DIR.mkdir(parents=True, exist_ok=True)

            for m, norm in validated:
                dest = CORPUS_DIR / norm
                if m.isdir():
                    dest.mkdir(parents=True, exist_ok=True)
                else:
                    dest.parent.mkdir(parents=True, exist_ok=True)
                    src = tf.extractfile(m)
                    if src is None:
                        raise ValueError(f"could not read archive member: {m.name!r}")
                    with src, dest.open("wb") as out:
                        shutil.copyfileobj(src, out)
    except Exception as e:
        print(f"Error: failed to extract {archive_path}: {e}", file=sys.stderr)
        return 1

    if not MANIFEST_PATH.is_file():
        print(f"Error: extracted archive did not contain {MANIFEST_PATH}", file=sys.stderr)
        return 1

    manifest = json.loads(MANIFEST_PATH.read_text())
    print(f"\n=== Release Corpus Extracted ({tag}) ===")
    for k, v in sorted(manifest.get("bucket_counts", {}).items()):
        print(f"  {k:<20} {v:5d}")
    print(f"Total files: {manifest.get('total_files', len(manifest.get('entries', [])))}")
    print(f"Manifest written to: {MANIFEST_PATH}")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Fetch and version-filter WP <= 8.1 .wpd corpus into reference/corpus/.")
    parser.add_argument("--govdocs-shards", type=int, default=100, help="Number of govdocs1 shards (000..N-1) to scan")
    parser.add_argument("--with-archive-isos", action="store_true", help="Download and inspect archive.org Legal Forms ISOs")
    parser.add_argument("--with-web-pages", action="store_true", help="Best-effort scrape direct .wpd links from reachable .gov/.edu pages")
    parser.add_argument("--clean-only", action="store_true", help="Collect only public-domain / permissive sources (skip CVE, fuzz, ISOs, web, local WP 8.1)")
    parser.add_argument("--package-release", metavar="DIR", default=None, help="Stage clean release bundle artifacts into DIR")
    parser.add_argument("--from-release", action="store_true", help="Download and extract pinned corpus release from GitHub Releases")
    parser.add_argument("--release-tag", default=DEFAULT_RELEASE_TAG, help=f"GitHub Release tag (default: {DEFAULT_RELEASE_TAG})")
    parser.add_argument("--release-asset", default=DEFAULT_RELEASE_ASSET, help=f"Release tarball asset name (default: {DEFAULT_RELEASE_ASSET})")
    parser.add_argument("--release-sha256", default=None, help="Expected SHA-256 hex digest for --from-release")
    parser.add_argument("--no-verify-sha256", action="store_true", help="Skip SHA-256 verification for --from-release")
    parser.add_argument("--max-wp-version", type=int, default=DEFAULT_MAX_WP_VERSION, help="Maximum WP major version to keep (default: 8)")
    args = parser.parse_args()

    if args.from_release:
        return fetch_from_release(
            tag=args.release_tag,
            asset_name=args.release_asset,
            expected_sha256=args.release_sha256,
            verify=not args.no_verify_sha256,
        )

    RAW_DIR.mkdir(parents=True, exist_ok=True)
    if FILTERED_DIR.exists():
        shutil.rmtree(FILTERED_DIR)
    FILTERED_DIR.mkdir(parents=True, exist_ok=True)

    candidates: List[Tuple[str, str, pathlib.Path]] = []
    collect_github_corpora(candidates, include_cve=not args.clean_only)
    collect_govdocs1(candidates, args.govdocs_shards)
    if args.clean_only:
        print("[3/6] Skipping SourceForge libwpd seed corpus (--clean-only)")
        print("[4/6] Skipping archive.org ISOs (--clean-only)")
        print("[5/6] Skipping web scrape (--clean-only)")
        print("[6/6] Skipping local WP 8.1 samples (--clean-only)")
    else:
        collect_libwpd_fuzz_corpus(candidates)
        if args.with_archive_isos:
            collect_archive_isos(candidates)
        else:
            print("[4/6] Skipping archive.org ISOs (pass --with-archive-isos)")
        if args.with_web_pages:
            collect_web_pages(candidates)
        else:
            print("[5/6] Skipping web scrape (pass --with-web-pages)")
        collect_local_wp81(candidates)

    print(f"\nDeduplicating and classifying {len(candidates)} candidate files (max_wp_version={args.max_wp_version})...")
    by_sha: Dict[str, Dict[str, object]] = {}
    for src, orig_name, path in candidates:
        try:
            data = path.read_bytes()
        except Exception:
            continue
        digest = sha256_bytes(data)
        if digest in by_sha:
            entry = by_sha[digest]
            srcs = entry["sources"]
            assert isinstance(srcs, list)
            if src not in srcs:
                srcs.append(src)
            continue
        by_sha[digest] = {
            "sha256": digest,
            "size": len(data),
            "orig_name": orig_name,
            "raw_path": str(path.relative_to(REPO_ROOT)),
            "sources": [src],
            "_data": data,
        }

    bucket_counts: Dict[str, int] = {}
    entries: List[Dict[str, object]] = []
    for digest, item in sorted(by_sha.items()):
        data = item.pop("_data")
        assert isinstance(data, bytes)
        sources = item["sources"]
        assert isinstance(sources, list)
        orig_name = str(item["orig_name"])
        cls = classify_file(data, orig_name, sources, max_wp_version=args.max_wp_version)
        item.update(cls)
        bucket = str(cls["bucket"])
        bucket_counts[bucket] = bucket_counts.get(bucket, 0) + 1
        if cls["decision"] == "keep":
            dest = FILTERED_DIR / bucket / f"{digest[:12]}_{safe_name(orig_name)}"
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(data)
            item["filtered_path"] = str(dest.relative_to(REPO_ROOT))
        else:
            item["filtered_path"] = None
        entries.append(item)

    manifest = {
        "max_wp_version": args.max_wp_version,
        "total_candidates": len(candidates),
        "unique_sha256": len(by_sha),
        "bucket_counts": dict(sorted(bucket_counts.items())),
        "entries": entries,
    }
    MANIFEST_PATH.write_text(json.dumps(manifest, indent=2) + "\n")

    print("\n=== Corpus Summary (unique SHA-256) ===")
    for k, v in sorted(bucket_counts.items()):
        print(f"  {k:<20} {v:5d}")
    print(f"Manifest written to: {MANIFEST_PATH}")

    if args.package_release:
        return package_release(
            stage_dir=pathlib.Path(args.package_release),
            entries=entries,
            max_wp_version=args.max_wp_version,
            release_tag=args.release_tag,
            asset_name=args.release_asset,
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
