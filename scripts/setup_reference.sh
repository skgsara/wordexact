#!/usr/bin/env bash
set -euo pipefail

# Acquire and extract Corel WordPerfect 8.1 for Linux and Type 1 fonts
# from the Corel Linux 1.2 ISO strictly into the gitignored /reference/ tree.
# NEVER commit any downloaded ISO, .deb, extracted binary, or font file.

ISO_PAGE_URL="https://archive.org/details/corel_linux_1.2"
ISO_URL="https://archive.org/download/corel_linux_1.2/corel_linux_1.2.iso"
ISO_NAME="corel_linux_1.2.iso"
ISO_SHA1="0986af734e505d11a9e30afc5a78c5199522e6d7"

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/.." && pwd)"
REF_DIR="${REPO_ROOT}/reference"
ISO_DIR="${REF_DIR}/iso"
DEBS_DIR="${REF_DIR}/debs"
WP81_DIR="${REF_DIR}/wp81"

LOCAL_ISO=""
SKIP_CHECKSUM=0

usage() {
    cat <<EOF
Usage: $(basename "$0") [OPTIONS]

Downloads (or uses a local copy of) the Corel Linux 1.2 ISO and extracts
wp-full_8.1-12_i386.deb plus Corel font packages (fonts-16, fonts-69, fonts-115)
into reference/wp81/.

Source page: ${ISO_PAGE_URL}

Options:
  --iso <path>       Use an existing local ISO file instead of downloading
  --skip-checksum    Skip SHA-1 verification (useful for alternate CLOS 1.2 dumps)
  -h, --help         Show this help message and exit
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --iso)
            if [[ $# -lt 2 ]]; then
                echo "Error: --iso requires a file path." >&2
                exit 1
            fi
            LOCAL_ISO="$2"
            shift 2
            ;;
        --skip-checksum)
            SKIP_CHECKSUM=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Error: unknown option '$1'." >&2
            usage >&2
            exit 1
            ;;
    esac
done

mkdir -p "${ISO_DIR}" "${DEBS_DIR}" "${WP81_DIR}"

if [[ -n "${LOCAL_ISO}" ]]; then
    if [[ ! -f "${LOCAL_ISO}" ]]; then
        echo "Error: local ISO not found: ${LOCAL_ISO}" >&2
        exit 1
    fi
    ISO_PATH="$(cd -- "$(dirname -- "${LOCAL_ISO}")" && pwd)/$(basename -- "${LOCAL_ISO}")"
    echo "Using local ISO: ${ISO_PATH}"
else
    ISO_PATH="${ISO_DIR}/${ISO_NAME}"
    if [[ ! -f "${ISO_PATH}" ]]; then
        echo "Downloading ${ISO_NAME} from ${ISO_URL} ..."
        if command -v curl >/dev/null 2>&1; then
            curl -fL -C - -o "${ISO_PATH}" "${ISO_URL}"
        elif command -v wget >/dev/null 2>&1; then
            wget -c -O "${ISO_PATH}" "${ISO_URL}"
        else
            echo "Error: neither curl nor wget is installed." >&2
            exit 1
        fi
    else
        echo "ISO already present at ${ISO_PATH}"
    fi
fi

if [[ "${SKIP_CHECKSUM}" -eq 0 ]]; then
    echo "Verifying SHA-1 checksum..."
    if ! command -v sha1sum >/dev/null 2>&1; then
        echo "Error: sha1sum is required for checksum verification (or pass --skip-checksum)." >&2
        exit 1
    fi
    ACTUAL_SHA1="$(sha1sum "${ISO_PATH}" | awk '{print $1}')"
    if [[ "${ACTUAL_SHA1}" != "${ISO_SHA1}" ]]; then
        echo "Error: SHA-1 mismatch for ${ISO_PATH}" >&2
        echo "  expected: ${ISO_SHA1}" >&2
        echo "  actual:   ${ACTUAL_SHA1}" >&2
        echo "If using a different Corel Linux 1.2 ISO dump, pass --skip-checksum." >&2
        exit 1
    fi
    echo "SHA-1 OK: ${ACTUAL_SHA1}"
else
    echo "Skipping SHA-1 verification (--skip-checksum)."
fi

MOUNT_DIR=""
cleanup() {
    if [[ -n "${MOUNT_DIR}" ]]; then
        if mountpoint -q "${MOUNT_DIR}" 2>/dev/null; then
            umount "${MOUNT_DIR}" || sudo umount "${MOUNT_DIR}" || true
        fi
        rmdir "${MOUNT_DIR}" 2>/dev/null || true
    fi
}
trap cleanup EXIT

extract_debs_with_7z() {
    echo "Listing ISO contents with 7z..."
    local listing
    listing="$(7z l -ba -slt "${ISO_PATH}" | awk -F' = ' '/^Path = /{print $2}')"

    local patterns=(
        "wp-full_8.1-12_i386.deb"
        "fonts-16"
        "fonts-69"
        "fonts-115"
    )
    local targets=()
    local missing=()

    for pat in "${patterns[@]}"; do
        local matched=""
        if [[ "${pat}" == "wp-full_8.1-12_i386.deb" ]]; then
            matched="$(printf '%s\n' "${listing}" | grep -iE '(^|/)wp-full_8\.1-12_i386\.deb$' | head -n 1 || true)"
            if [[ -z "${matched}" ]]; then
                matched="$(printf '%s\n' "${listing}" | grep -iE '(^|/)wp-full_8\.1[^/]*_i386\.deb$' | head -n 1 || true)"
            fi
        else
            matched="$(printf '%s\n' "${listing}" | grep -iE "(^|/)${pat}(_[^/]*)?\.deb$" | head -n 1 || true)"
        fi

        if [[ -z "${matched}" ]]; then
            missing+=("${pat}")
        else
            targets+=("${matched}")
        fi
    done

    if [[ ${#missing[@]} -gt 0 ]]; then
        echo "Error: failed to locate required package(s) in ISO: ${missing[*]}" >&2
        echo "Matching .deb files found (first 30):" >&2
        printf '%s\n' "${listing}" | grep -iE '\.deb$' | grep -iE 'wp-|font' | head -n 30 >&2 || true
        exit 1
    fi

    echo "Extracting ${#targets[@]} .deb package(s) into ${DEBS_DIR}..."
    for entry in "${targets[@]}"; do
        echo "  -> ${entry}"
        7z e -y -o"${DEBS_DIR}" "${ISO_PATH}" "${entry}" >/dev/null
    done
}

extract_debs_with_mount() {
    echo "7z not found; falling back to read-only loop mount..."
    MOUNT_DIR="$(mktemp -d)"
    if ! mount -o loop,ro "${ISO_PATH}" "${MOUNT_DIR}" 2>/dev/null; then
        sudo mount -o loop,ro "${ISO_PATH}" "${MOUNT_DIR}"
    fi

    local wp_deb=""
    wp_deb="$(find "${MOUNT_DIR}" -type f -iname 'wp-full_8.1-12_i386.deb' | head -n 1 || true)"
    if [[ -z "${wp_deb}" ]]; then
        wp_deb="$(find "${MOUNT_DIR}" -type f -iname 'wp-full_8.1*_i386.deb' | head -n 1 || true)"
    fi
    if [[ -z "${wp_deb}" ]]; then
        echo "Error: wp-full_8.1*_i386.deb not found inside mounted ISO." >&2
        exit 1
    fi
    cp -f "${wp_deb}" "${DEBS_DIR}/"

    local missing=()
    for fam in fonts-16 fonts-69 fonts-115; do
        local fdeb=""
        fdeb="$(find "${MOUNT_DIR}" -type f \( -iname "${fam}.deb" -o -iname "${fam}_*.deb" \) | head -n 1 || true)"
        if [[ -z "${fdeb}" ]]; then
            missing+=("${fam}")
        else
            cp -f "${fdeb}" "${DEBS_DIR}/"
        fi
    done

    if [[ ${#missing[@]} -gt 0 ]]; then
        echo "Error: missing required font package(s) in mounted ISO: ${missing[*]}" >&2
        exit 1
    fi
}

if ! command -v dpkg-deb >/dev/null 2>&1; then
    echo "Error: dpkg-deb is required (install dpkg-dev)." >&2
    exit 1
fi

if command -v 7z >/dev/null 2>&1; then
    extract_debs_with_7z
else
    extract_debs_with_mount
fi

echo "Unpacking .deb packages into ${WP81_DIR} with dpkg-deb -x..."
WP_DEB="$(find "${DEBS_DIR}" -maxdepth 1 -type f -iname 'wp-full_8.1*_i386.deb' | sort | head -n 1 || true)"
if [[ -z "${WP_DEB}" ]]; then
    echo "Error: extracted wp-full_8.1*_i386.deb not found in ${DEBS_DIR}." >&2
    exit 1
fi

dpkg-deb -x "${WP_DEB}" "${WP81_DIR}"
echo "  Unpacked: $(basename -- "${WP_DEB}")"

for fam in fonts-16 fonts-69 fonts-115; do
    FDEB="$(find "${DEBS_DIR}" -maxdepth 1 -type f \( -iname "${fam}.deb" -o -iname "${fam}_*.deb" \) | sort | head -n 1 || true)"
    if [[ -z "${FDEB}" ]]; then
        echo "Error: extracted ${fam} .deb not found in ${DEBS_DIR}." >&2
        exit 1
    fi
    dpkg-deb -x "${FDEB}" "${WP81_DIR}"
    echo "  Unpacked: $(basename -- "${FDEB}")"
done

echo ""
echo "=== Reference Extraction Summary ==="
XWP_PATHS="$(find "${WP81_DIR}" -type f -name 'xwp' 2>/dev/null || true)"
if [[ -n "${XWP_PATHS}" ]]; then
    echo "xwp binary location(s):"
    printf '%s\n' "${XWP_PATHS}" | sed 's/^/  - /'
else
    echo "Warning: 'xwp' binary not found under ${WP81_DIR}" >&2
fi

PFB_COUNT="$(find "${WP81_DIR}" -type f -iname '*.pfb' 2>/dev/null | wc -l | tr -d ' ')"
AFM_COUNT="$(find "${WP81_DIR}" -type f -iname '*.afm' 2>/dev/null | wc -l | tr -d ' ')"
echo "Extracted font files: ${PFB_COUNT} .pfb, ${AFM_COUNT} .afm"
echo ""
echo "REMINDER: /reference/ is gitignored. Never commit Corel binaries, ISOs, .deb files, or fonts."
