#!/usr/bin/env bash
# Build the optimized Linux programs of one target against an old glibc.
#
#   packaging/linux/build.sh <x86_64|i686|aarch64|armv7> [OUT_DIR]
#
# Runs inside a clean debian:bullseye container (amd64) and cross-compiles the other three targets.
# Bullseye has glibc 2.31, so the programs start on Debian 11+, Ubuntu 20.04+, RHEL 9 and the like.
# The result is OUT_DIR/{wp-gui,wp-cli,build-info.txt}.
#
# Behind a proxy that only tunnels HTTPS set WX_APT_HTTPS=1, and mount its CA bundle at
# /etc/ssl/certs/ca-certificates.crt.
set -euo pipefail

ARCH="${1:?usage: build.sh <x86_64|i686|aarch64|armv7> [OUT_DIR]}"
OUT="${2:-dist/linux-${ARCH}}"
SRC="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
MAX_GLIBC=2.31

case "${ARCH}" in
  x86_64)  TARGET=x86_64-unknown-linux-gnu;      DEB=amd64; GNU=x86_64-linux-gnu;    CROSS="g++" ;;
  i686)    TARGET=i686-unknown-linux-gnu;        DEB=i386;  GNU=i686-linux-gnu;      CROSS="g++-i686-linux-gnu" ;;
  aarch64) TARGET=aarch64-unknown-linux-gnu;     DEB=arm64; GNU=aarch64-linux-gnu;   CROSS="g++-aarch64-linux-gnu" ;;
  armv7)   TARGET=armv7-unknown-linux-gnueabihf; DEB=armhf; GNU=arm-linux-gnueabihf; CROSS="g++-arm-linux-gnueabihf" ;;
  *) echo "unknown architecture: ${ARCH}" >&2; exit 2 ;;
esac
# Debian keeps i386 libraries under i386-linux-gnu, the compiler is called i686-linux-gnu-gcc.
LIBDIR="${GNU/i686/i386}"

CMAKE_VERSION=3.31.6
CMAKE_SHA256=5a1133ff103c71eb5120e2cc3de922733e7d8a26a98ae716397e8676adb367bf

export DEBIAN_FRONTEND=noninteractive
export RUSTUP_HOME="${RUSTUP_HOME:-/opt/rustup}" CARGO_HOME="${CARGO_HOME:-/opt/cargo}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/opt/target}"
export PATH="${CARGO_HOME}/bin:/opt/cmake/bin:${PATH}"

# Bullseye's support ended in 2026; its packages, security updates included, live on in the archive.
sed -i 's|deb.debian.org|archive.debian.org|g' /etc/apt/sources.list
echo 'Acquire::Check-Valid-Until "false";' >/etc/apt/apt.conf.d/99archive
"${SRC}/packaging/linux/apt_setup.sh"
dpkg --add-architecture "${DEB}"
apt-get update -q
L="libx11-dev libxext-dev libxft-dev libxinerama-dev libxcursor-dev libxrender-dev libxfixes-dev libfontconfig1-dev"
# shellcheck disable=SC2046,SC2086  # lists of names
apt-get install -yq --no-install-recommends ca-certificates curl make ninja-build pkg-config file binutils git \
  gcc g++ ${CROSS} $(printf "%s:${DEB} " ${L})

if ! [ -x /opt/cmake/bin/cmake ]; then   # fltk-sys needs CMake 3.28, bullseye has 3.18
  curl -fsSL --retry 3 -o /tmp/cmake.tar.gz \
    "https://github.com/Kitware/CMake/releases/download/v${CMAKE_VERSION}/cmake-${CMAKE_VERSION}-linux-x86_64.tar.gz"
  echo "${CMAKE_SHA256}  /tmp/cmake.tar.gz" | sha256sum -c -
  mkdir -p /opt/cmake && tar -xzf /tmp/cmake.tar.gz -C /opt/cmake --strip-components=1
fi
if ! command -v cargo >/dev/null; then
  curl --proto '=https' --tlsv1.2 -fsSL --retry 3 https://sh.rustup.rs -o /tmp/rustup.sh
  sh /tmp/rustup.sh -y --profile minimal --default-toolchain "${RUST_TOOLCHAIN:-stable}" >/dev/null
fi
rustup target add "${TARGET}"

if [ "${ARCH}" != x86_64 ]; then
  cat >/tmp/toolchain.cmake <<CMAKE
set(CMAKE_SYSTEM_NAME Linux)
set(CMAKE_SYSTEM_PROCESSOR ${ARCH})
set(CMAKE_C_COMPILER ${GNU}-gcc)
set(CMAKE_CXX_COMPILER ${GNU}-g++)
set(CMAKE_LIBRARY_ARCHITECTURE ${LIBDIR})
set(CMAKE_FIND_ROOT_PATH /usr/${GNU} /usr/lib/${LIBDIR} /usr/include/${LIBDIR})
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE BOTH)
set(CMAKE_FIND_ROOT_PATH_MODE_PACKAGE ONLY)
CMAKE
  T="${TARGET//-/_}"
  export CFLTK_TOOLCHAIN=/tmp/toolchain.cmake
  export "CC_${T}=${GNU}-gcc" "CXX_${T}=${GNU}-g++" "AR_${T}=${GNU}-ar"
  export "CARGO_TARGET_${T^^}_LINKER=${GNU}-gcc"
  export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_LIBDIR="/usr/lib/${LIBDIR}/pkgconfig:/usr/share/pkgconfig"
fi

cd "${SRC}"
# One cargo call for both programs would link them against the same features; no-pango belongs to wp-gui.
cargo build --locked --release -p wp-gui --features no-pango --target "${TARGET}"
cargo build --locked --release -p wp-cli --target "${TARGET}"

BIN="${CARGO_TARGET_DIR}/${TARGET}/release"
mkdir -p "${OUT}"
cp "${BIN}/wp-gui" "${BIN}/wp-cli" "${OUT}/"
"${SRC}/packaging/linux/check_elf.sh" "${MAX_GLIBC}" "${OUT}/wp-gui" "${OUT}/wp-cli"
{
  echo "target ${TARGET}"
  echo "built in $(. /etc/os-release; echo "${PRETTY_NAME}"), glibc $(ldd --version | head -1 | grep -o '[0-9.]*$')"
  rustc --version
  "${GNU}-gcc" --version | head -1
  cmake --version | head -1
} | tee "${OUT}/build-info.txt"
