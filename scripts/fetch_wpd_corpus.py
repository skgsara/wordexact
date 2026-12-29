#!/usr/bin/env python3
"""Fetch, deduplicate, and version-filter real-world WordPerfect (<= 8.1) files.

All downloaded assets live strictly inside the gitignored `reference/corpus/` tree.
Uses Python 3 standard library only (plus `curl` and `7z` CLI tools when needed).
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import html
import json
import os
import pathlib
import re
import shutil
import struct
import subprocess
import sys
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


def collect_github_corpora(candidates: List[Tuple[str, str, pathlib.Path]]) -> None:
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
    ok = 0
    for src, url, rel in gh_files:
        dest = RAW_DIR / "github" / rel
        if download_url(url, dest):
            candidates.append((src, os.path.basename(rel), dest))
            ok += 1
    print(f"  GitHub files ready: {ok}/{len(gh_files)}")


def collect_libwpd_fuzz_corpus(candidates: List[Tuple[str, str, pathlib.Path]]) -> None:
    print("[2/6] Fetching SourceForge libwpd OSS-Fuzz seed corpus...")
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


def _scan_govdocs_shard(shard: int, out_dir: pathlib.Path) -> List[Tuple[str, str, pathlib.Path]]:
    url = f"https://digitalcorpora.s3.amazonaws.com/corpora/files/govdocs1/zipfiles/{shard:03d}.zip"
    found: List[Tuple[str, str, pathlib.Path]] = []
    try:
        req = urllib.request.Request(url, method="HEAD", headers={"User-Agent": "wordexact-corpus/0.1"})
        with urllib.request.urlopen(req, timeout=15) as r:
            size = int(r.headers["Content-Length"])
        tail_len = min(size, 262144)
        tail = _http_range(url, size - tail_len, size - 1)
        eocd = tail.rfind(b"PK\x05\x06")
        if eocd < 0:
            return found
        cd_size, cd_off = struct.unpack_from("<II", tail, eocd + 12)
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
            dest = out_dir / f"{shard:03d}_{safe_name(name)}"
            if not dest.exists():
                # Read local file header (30 bytes) + compressed payload with generous header slack.
                lhdr = _http_range(url, lhdr_off, lhdr_off + 29)
                if lhdr[:4] != b"PK\x03\x04":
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
    except Exception:
        return found
    return found


def collect_govdocs1(candidates: List[Tuple[str, str, pathlib.Path]], num_shards: int) -> None:
    if num_shards <= 0:
        print("[3/6] Skipping govdocs1 (--govdocs-shards=0)")
        return
    print(f"[3/6] Scanning {num_shards} DigitalCorpora govdocs1 shards via HTTP Range...")
    out_dir = RAW_DIR / "govdocs1"
    out_dir.mkdir(parents=True, exist_ok=True)
    cache_marker = out_dir / f".scanned_{num_shards}"
    total = 0
    if cache_marker.exists():
        for p in sorted(out_dir.iterdir()):
            if p.is_file() and not p.name.startswith("."):
                m = re.match(r"^(\d{3})_(.+)$", p.name)
                src = f"govdocs1:{m.group(1)}" if m else "govdocs1"
                candidates.append((src, m.group(2) if m else p.name, p))
                total += 1
        print(f"  govdocs1 cached files ready: {total}")
        return
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as ex:
        for res in ex.map(lambda s: _scan_govdocs_shard(s, out_dir), range(num_shards)):
            for item in res:
                candidates.append(item)
                total += 1
    cache_marker.write_text(f"scanned {num_shards} shards, found {total} files\n")
    print(f"  govdocs1 files extracted: {total}")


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


def main() -> int:
    parser = argparse.ArgumentParser(description="Fetch and version-filter WP <= 8.1 .wpd corpus into reference/corpus/.")
    parser.add_argument("--govdocs-shards", type=int, default=100, help="Number of govdocs1 shards (000..N-1) to scan")
    parser.add_argument("--with-archive-isos", action="store_true", help="Download and inspect archive.org Legal Forms ISOs")
    parser.add_argument("--with-web-pages", action="store_true", help="Best-effort scrape direct .wpd links from reachable .gov/.edu pages")
    parser.add_argument("--max-wp-version", type=int, default=DEFAULT_MAX_WP_VERSION, help="Maximum WP major version to keep (default: 8)")
    args = parser.parse_args()

    RAW_DIR.mkdir(parents=True, exist_ok=True)
    if FILTERED_DIR.exists():
        shutil.rmtree(FILTERED_DIR)
    FILTERED_DIR.mkdir(parents=True, exist_ok=True)

    candidates: List[Tuple[str, str, pathlib.Path]] = []
    collect_github_corpora(candidates)
    collect_libwpd_fuzz_corpus(candidates)
    collect_govdocs1(candidates, args.govdocs_shards)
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
    MANIFEST_PATH.write_text(json.dumps(manifest, indent=2))

    print("\n=== Corpus Summary (unique SHA-256) ===")
    for k, v in sorted(bucket_counts.items()):
        print(f"  {k:<20} {v:5d}")
    print(f"Manifest written to: {MANIFEST_PATH}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
