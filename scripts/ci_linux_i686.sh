#!/usr/bin/env bash
set -euo pipefail

export DEBIAN_FRONTEND=noninteractive
export RUSTUP_HOME=/tmp/rustup
export CARGO_HOME=/tmp/cargo
export CARGO_TARGET_DIR=/tmp/target
export PATH="/tmp/cargo/bin:$PATH"

FONT_DIR="${1:-ci-test-font}"
OUT_HOST_DIR="${2:-ci-parity-out}"
TARGET="i686-unknown-linux-gnu"

echo "=== Installing i686 minimal X11 (no-pango) build & Xvfb dependencies ==="
echo "deb http://deb.debian.org/debian bookworm-backports main" >/etc/apt/sources.list.d/bookworm-backports.list
apt-get update
apt-get install -y --no-install-recommends \
  ca-certificates curl build-essential pkg-config ninja-build file \
  libx11-dev libxext-dev libxft-dev libxinerama-dev \
  libxcursor-dev libxrender-dev libxfixes-dev libfontconfig1-dev \
  xvfb xauth python3
apt-get install -y --no-install-recommends -t bookworm-backports cmake
cmake --version

echo "=== Installing Rust stable for ${TARGET} ==="
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
rustc --version
cargo --version
uname -m

echo "=== Running workspace unit tests on ${TARGET} ==="
cargo test --workspace --target "${TARGET}" --exclude wp-gui
cargo test -p wp-gui --features no-pango --target "${TARGET}"

echo "=== Building wp-gui (no-pango) and wp-cli on ${TARGET} ==="
cargo build -p wp-gui --features no-pango --target "${TARGET}"
cargo build -p wp-cli --target "${TARGET}"

GUI_BIN="${CARGO_TARGET_DIR}/${TARGET}/debug/wp-gui"
CLI_BIN="${CARGO_TARGET_DIR}/${TARGET}/debug/wp-cli"

FILE_OUT="$(file "${GUI_BIN}")"
echo "file wp-gui: ${FILE_OUT}"
echo "${FILE_OUT}" | grep -q "ELF 32-bit LSB"
echo "${FILE_OUT}" | grep -q "Intel 80386"

echo "=== Verifying ELF symbol isolation (zero exported FT_* symbols) ==="
if nm -D "${GUI_BIN}" | grep -E ' [TW] FT_'; then
  echo "ERROR: wp-gui exports FT_* symbols dynamically!" >&2
  exit 1
fi
echo "OK: zero dynamic FT_* exports in wp-gui"

echo "=== Running 82-digest parity suite on linux-i686 ==="
python3 scripts/run_ci_parity.py \
  --platform linux-i686 \
  --target "${TARGET}" \
  --wp-gui "${GUI_BIN}" \
  --wp-cli "${CLI_BIN}" \
  --font-dir "${FONT_DIR}" \
  --out-dir /tmp/ci-parity-out \
  --use-xvfb

mkdir -p "${OUT_HOST_DIR}"
cp /tmp/ci-parity-out/parity-linux-i686.json "${OUT_HOST_DIR}/parity-linux-i686.json"
chmod 666 "${OUT_HOST_DIR}/parity-linux-i686.json"
ls -la "${OUT_HOST_DIR}/parity-linux-i686.json"
