#!/usr/bin/env bash
set -euo pipefail

# Clean-room helper to run native 32-bit WordPerfect 8.1 (xwp) inside an
# ephemeral debian:bookworm-slim Docker container against a host Xvfb server.
#
# Why Docker + --tmpfs?
# - Linux kernel CONFIG_IA32_EMULATION=y executes ELF32 i386 xwp natively.
# - Mounting reference/sysroot pieces at their real root paths avoids qemu -L
#   lstat("/") translation mismatches.
# - Mounting --tmpfs /work and --tmpfs /home/wp avoids overlayfs st_ino != d_ino
#   mismatches that break 1997 libc5 userspace getcwd().
#
# All proprietary Corel assets live strictly under gitignored /reference/.

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/.." && pwd)"
REF_DIR="${REPO_ROOT}/reference"
ISO_PATH="${REF_DIR}/iso/corel_linux_1.2.iso"
DEBS_DIR="${REF_DIR}/debs"
RUNTIME_DEBS_DIR="${DEBS_DIR}/runtime"
SYSROOT="${REF_DIR}/sysroot"
DOCKER_IMAGE="debian:bookworm-slim"

DISPLAY_NUM=77
SCREEN_SPEC="1024x768x24"
WAIT_SECS=4
SCREENSHOT=""
OUT_DIR="${REF_DIR}/oracle_out"
DOC_PATH=""
SETUP_ONLY=0

usage() {
    cat <<EOF
Usage: $(basename "$0") [OPTIONS] [DOCUMENT.wpd]

Idempotently prepares reference/sysroot/ (from reference/iso/ and reference/debs/),
generates shlib10/wp.drs via wpfi if missing, launches host Xvfb, and runs native
WordPerfect 8.1 (xwp) in an ephemeral Docker container.

Options:
  --display <N>         X11 display number for Xvfb (default: ${DISPLAY_NUM})
  --screen <WxHxD>      Xvfb screen geometry (default: ${SCREEN_SPEC})
  --wait <secs>         Seconds to wait after launching xwp (default: ${WAIT_SECS})
  --screenshot <path>   Capture root window PNG via ImageMagick import
  --out-dir <dir>       Host directory bind-mounted to /out (default: reference/oracle_out)
  --setup-only          Only prepare sysroot and wp.drs, then exit
  -h, --help            Show this help message and exit
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --display) DISPLAY_NUM="$2"; shift 2 ;;
        --screen) SCREEN_SPEC="$2"; shift 2 ;;
        --wait) WAIT_SECS="$2"; shift 2 ;;
        --screenshot) SCREENSHOT="$2"; shift 2 ;;
        --out-dir) OUT_DIR="$2"; shift 2 ;;
        --setup-only) SETUP_ONLY=1; shift ;;
        -h|--help) usage; exit 0 ;;
        -*)
            echo "Error: unknown option '$1'." >&2
            usage >&2
            exit 1
            ;;
        *)
            DOC_PATH="$1"
            shift
            ;;
    esac
done

ensure_sysroot() {
    if [[ ! -d "${DEBS_DIR}" ]] || [[ -z "$(find "${DEBS_DIR}" -maxdepth 1 -name 'wp-full_*.deb' 2>/dev/null)" ]]; then
        echo "Error: reference/debs/wp-full_*.deb not found. Run ./scripts/setup_reference.sh first." >&2
        exit 1
    fi

    if [[ ! -f "${SYSROOT}/usr/lib/wp8/wpbin/xwp" ]] || [[ ! -f "${SYSROOT}/lib/ld-linux.so.1.9.11" ]] || [[ ! -d "${SYSROOT}/usr/X11R6/lib/X11/locale" ]]; then
        echo "Populating ${SYSROOT}..."
        mkdir -p "${RUNTIME_DEBS_DIR}" "${SYSROOT}"
        if [[ ! -f "${ISO_PATH}" ]]; then
            echo "Error: ${ISO_PATH} not found (needed to extract libc5/X11 runtime .debs)." >&2
            exit 1
        fi
        local runtime_debs=(
            "dists/corellinux-1.2/corel_updates/binary-i386/base/ldso_1.9.11-9.deb"
            "dists/corellinux-1.2/main/binary-i386/oldlibs/libc5_5.4.46-3.deb"
            "dists/corellinux-1.2/corel/binary-i386/x11/xlib6_3.3.6-2.99.slink.1_i386.deb"
            "dists/corellinux-1.2/corel/binary-i386/x11/xlib6g_3.3.6-2.99.slink.1_i386.deb"
            "dists/corellinux-1.2/main/binary-i386/oldlibs/xpm4.7_3.4j-0.6.deb"
        )
        7z e -y -o"${RUNTIME_DEBS_DIR}" "${ISO_PATH}" "${runtime_debs[@]}" >/dev/null
        for deb in "${RUNTIME_DEBS_DIR}"/*.deb "${DEBS_DIR}"/*.deb; do
            dpkg-deb -x "${deb}" "${SYSROOT}"
        done
    fi

    if [[ ! -f "${SYSROOT}/usr/X11R6/lib/X11/fonts/Type1/fonts.dir" ]]; then
        echo "Generating Type1 fonts.scale and fonts.dir..."
        (cd "${SYSROOT}/usr/X11R6/lib/X11/fonts/Type1" && mkfontscale && mkfontdir)
    fi

    if [[ ! -f "${SYSROOT}/usr/lib/wp8/shlib10/wp.drs" ]]; then
        echo "Running wpfi inside Docker to generate shlib10/wp.drs..."
        docker run --rm --user "$(id -u):$(id -g)" \
            -v "${SYSROOT}/lib/ld-linux.so.1.9.11:/lib/ld-linux.so.1:ro" \
            -v "${SYSROOT}/usr/lib/wp8:/usr/lib/wp8" \
            -v "${SYSROOT}/usr/lib/libc5-compat:/usr/lib/libc5-compat:ro" \
            -v "${SYSROOT}/usr/X11R6:/usr/X11R6:ro" \
            --tmpfs /work:rw,mode=1777 \
            --tmpfs /home/wp:rw,mode=1777 \
            -e HOME=/home/wp -e LANG=C -e LC_ALL=C \
            -e PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
            -e LD_LIBRARY_PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shlib10:/usr/lib/libc5-compat:/lib:/usr/lib \
            -w /work \
            "${DOCKER_IMAGE}" \
            /usr/lib/wp8/shbin10/wpfi
    fi
}

ensure_sysroot

if [[ "${SETUP_ONLY}" -eq 1 ]]; then
    echo "Sysroot and wp.drs ready at ${SYSROOT}"
    exit 0
fi

mkdir -p "${OUT_DIR}"
OUT_DIR_ABS="$(cd -- "${OUT_DIR}" && pwd)"

CONTAINER_NAME="wordexact_wp81_$$"
XVFB_PID=""
cleanup() {
    docker rm -f "${CONTAINER_NAME}" >/dev/null 2>&1 || true
    if [[ -n "${XVFB_PID}" ]]; then
        kill "${XVFB_PID}" 2>/dev/null || true
    fi
}
trap cleanup EXIT

FP="/usr/share/fonts/X11/misc,/usr/share/fonts/X11/75dpi,/usr/share/fonts/X11/100dpi,/usr/share/fonts/X11/Type1,${SYSROOT}/usr/lib/wp8/shlib10/fonts,${SYSROOT}/usr/X11R6/lib/X11/fonts/Type1"
Xvfb ":${DISPLAY_NUM}" -screen 0 "${SCREEN_SPEC}" -ac -fp "${FP}" >"${REF_DIR}/xvfb_${DISPLAY_NUM}.log" 2>&1 &
XVFB_PID=$!
sleep 1

DOCKER_ARGS=(
    run -d --rm --name "${CONTAINER_NAME}"
    --user "$(id -u):$(id -g)"
    -v /tmp/.X11-unix:/tmp/.X11-unix
    -v "${SYSROOT}/lib/ld-linux.so.1.9.11:/lib/ld-linux.so.1:ro"
    -v "${SYSROOT}/usr/lib/wp8:/usr/lib/wp8"
    -v "${SYSROOT}/usr/lib/libc5-compat:/usr/lib/libc5-compat:ro"
    -v "${SYSROOT}/usr/X11R6:/usr/X11R6:ro"
    -v "${OUT_DIR_ABS}:/out"
    --tmpfs /work:rw,mode=1777
    --tmpfs /home/wp:rw,mode=1777
    -e "DISPLAY=:${DISPLAY_NUM}"
    -e HOME=/home/wp -e LANG=C -e LC_ALL=C
    -e PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
    -e LD_LIBRARY_PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shlib10:/usr/lib/libc5-compat:/lib:/usr/lib
    -w /work
    "${DOCKER_IMAGE}"
    /usr/lib/wp8/wpbin/xwp -display ":${DISPLAY_NUM}"
)

if [[ -n "${DOC_PATH}" ]]; then
    if [[ ! -f "${DOC_PATH}" ]]; then
        echo "Error: document not found: ${DOC_PATH}" >&2
        exit 1
    fi
    DOC_ABS="$(cd -- "$(dirname -- "${DOC_PATH}")" && pwd)/$(basename -- "${DOC_PATH}")"
    DOC_NAME="$(basename -- "${DOC_ABS}")"
    DOCKER_ARGS=(
        run -d --rm --name "${CONTAINER_NAME}"
        --user "$(id -u):$(id -g)"
        -v /tmp/.X11-unix:/tmp/.X11-unix
        -v "${SYSROOT}/lib/ld-linux.so.1.9.11:/lib/ld-linux.so.1:ro"
        -v "${SYSROOT}/usr/lib/wp8:/usr/lib/wp8"
        -v "${SYSROOT}/usr/lib/libc5-compat:/usr/lib/libc5-compat:ro"
        -v "${SYSROOT}/usr/X11R6:/usr/X11R6:ro"
        -v "${OUT_DIR_ABS}:/out"
        -v "${DOC_ABS}:/in/${DOC_NAME}:ro"
        --tmpfs /work:rw,mode=1777
        --tmpfs /home/wp:rw,mode=1777
        -e "DISPLAY=:${DISPLAY_NUM}"
        -e HOME=/home/wp -e LANG=C -e LC_ALL=C
        -e PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shbin10:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
        -e LD_LIBRARY_PATH=/usr/lib/wp8/wpbin:/usr/lib/wp8/shlib10:/usr/lib/libc5-compat:/lib:/usr/lib
        -w /work
        "${DOCKER_IMAGE}"
        sh -c 'cp "$1" "/work/$2" && chmod u+w "/work/$2" && exec /usr/lib/wp8/wpbin/xwp -display "$3" "/work/$2"' _ "/in/${DOC_NAME}" "${DOC_NAME}" ":${DISPLAY_NUM}"
    )
fi

docker "${DOCKER_ARGS[@]}" >/dev/null
sleep "${WAIT_SECS}"

if ! docker ps --filter "name=^/${CONTAINER_NAME}$" --format '{{.Names}}' | grep -qx "${CONTAINER_NAME}"; then
    echo "Error: xwp container exited early." >&2
    exit 1
fi

if [[ -n "${SCREENSHOT}" ]]; then
    DISPLAY=":${DISPLAY_NUM}" import -window root "${SCREENSHOT}"
    echo "Captured screenshot: ${SCREENSHOT}"
fi

echo "WP 8.1 running on :${DISPLAY_NUM} (container ${CONTAINER_NAME}); exiting and cleaning up."
