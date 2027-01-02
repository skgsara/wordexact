#!/usr/bin/env bash
set -euo pipefail

export DEBIAN_FRONTEND=noninteractive
export RUSTUP_HOME=/tmp/rustup
export CARGO_HOME=/tmp/cargo
export CARGO_TARGET_DIR=/tmp/target
export PATH="/tmp/cargo/bin:$PATH"

FONT_DIR="${1:-ci-test-font}"
OUT_HOST_DIR="${2:-ci-parity-out}"
TARGET="armv7-unknown-linux-gnueabihf"

echo "=== Enabling armhf multiarch and installing cross-build + QEMU dependencies ==="
dpkg --add-architecture armhf
echo "deb http://deb.debian.org/debian bookworm-backports main" >/etc/apt/sources.list.d/bookworm-backports.list
apt-get update
apt-get install -y --no-install-recommends \
  ca-certificates curl build-essential crossbuild-essential-armhf \
  ninja-build pkg-config file binutils-arm-linux-gnueabihf \
  libx11-dev:armhf libxext-dev:armhf libxft-dev:armhf libxinerama-dev:armhf \
  libxcursor-dev:armhf libxrender-dev:armhf libxfixes-dev:armhf libfontconfig1-dev:armhf \
  libc6:armhf libstdc++6:armhf libgcc-s1:armhf \
  qemu-user-static xvfb xauth python3
apt-get install -y --no-install-recommends -t bookworm-backports cmake
cmake --version

echo "=== Installing Rust stable + ${TARGET} target ==="
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable --target "${TARGET}"
rustc --version
cargo --version

cat >/tmp/armhf-toolchain.cmake <<'EOF'
set(CMAKE_SYSTEM_NAME Linux)
set(CMAKE_SYSTEM_PROCESSOR arm)
set(CMAKE_C_COMPILER arm-linux-gnueabihf-gcc)
set(CMAKE_CXX_COMPILER arm-linux-gnueabihf-g++)
set(CMAKE_LIBRARY_ARCHITECTURE arm-linux-gnueabihf)
set(CMAKE_FIND_ROOT_PATH /usr/arm-linux-gnueabihf /usr/lib/arm-linux-gnueabihf /usr/include/arm-linux-gnueabihf)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE BOTH)
set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)
EOF

export CFLTK_TOOLCHAIN=/tmp/armhf-toolchain.cmake
export CC_armv7_unknown_linux_gnueabihf=arm-linux-gnueabihf-gcc
export CXX_armv7_unknown_linux_gnueabihf=arm-linux-gnueabihf-g++
export AR_armv7_unknown_linux_gnueabihf=arm-linux-gnueabihf-ar
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_LINKER=arm-linux-gnueabihf-gcc
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_GNUEABIHF_RUNNER=qemu-arm-static
export PKG_CONFIG_ALLOW_CROSS=1
export PKG_CONFIG_LIBDIR=/usr/lib/arm-linux-gnueabihf/pkgconfig:/usr/share/pkgconfig

# Under QEMU the tests, not the compiler, take the time. Light optimization makes them several times
# faster; overflow checks and debug assertions stay on.
export CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_PROFILE_DEV_DEBUG=line-tables-only

echo "=== Running workspace unit tests on ${TARGET} via qemu-arm-static ==="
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
echo "${FILE_OUT}" | grep -q "ARM, EABI5"

echo "=== Verifying ELF symbol isolation (zero exported FT_* symbols) ==="
if arm-linux-gnueabihf-nm -D "${GUI_BIN}" | grep -E ' [TW] FT_'; then
  echo "ERROR: wp-gui exports FT_* symbols dynamically!" >&2
  exit 1
fi
echo "OK: zero dynamic FT_* exports in armv7 wp-gui"

mkdir -p /tmp/bin
cat >/tmp/bin/wp-gui <<EOF
#!/usr/bin/env bash
exec qemu-arm-static "${GUI_BIN}" "\$@"
EOF
cat >/tmp/bin/wp-cli <<EOF
#!/usr/bin/env bash
exec qemu-arm-static "${CLI_BIN}" "\$@"
EOF
chmod +x /tmp/bin/wp-gui /tmp/bin/wp-cli

echo "=== Running 82-digest parity suite on linux-armv7 via qemu-arm-static ==="
python3 scripts/run_ci_parity.py \
  --platform linux-armv7 \
  --target "${TARGET}" \
  --wp-gui /tmp/bin/wp-gui \
  --wp-cli /tmp/bin/wp-cli \
  --font-dir "${FONT_DIR}" \
  --out-dir /tmp/ci-parity-out \
  --use-xvfb

mkdir -p "${OUT_HOST_DIR}"
cp /tmp/ci-parity-out/parity-linux-armv7.json "${OUT_HOST_DIR}/parity-linux-armv7.json"
chmod 666 "${OUT_HOST_DIR}/parity-linux-armv7.json"
ls -la "${OUT_HOST_DIR}/parity-linux-armv7.json"
