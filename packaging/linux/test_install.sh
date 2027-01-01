#!/usr/bin/env bash
# Install the package on clean systems, use it, and remove it again.
#
#   packaging/linux/test_install.sh PACKAGE.deb|PACKAGE.tar.gz [IMAGE]...
#
# Without an image: debian:bookworm, debian:trixie, ubuntu:22.04 and ubuntu:24.04. Each test runs
# in a container of its own, all at the same time. WX_DOCKER_ARGS adds arguments to `docker run`.
# WX_DISPLAY is the first X display number to use (99): with `--network host` the containers see
# each other's displays.
set -euo pipefail

inside() {
  local package="$1" log
  export DEBIAN_FRONTEND=noninteractive HOME=/root
  check() { echo "  ok: $*"; }
  fail() { echo "  FAILED: $*" >&2; exit 1; }
  sh /src/packaging/linux/apt_setup.sh
  # Container images leave manual pages and documents out of every package; a real system does not.
  rm -f /etc/dpkg/dpkg.cfg.d/docker /etc/dpkg/dpkg.cfg.d/excludes
  apt-get update -qq
  find / -xdev \( -path /proc -o -path /var -o -path /tmp \) -prune -o -name '*wordexact*' -print >/tmp/before
  [ ! -s /tmp/before ] || fail "wordexact is there before it is installed"

  # Only the package and what it asks for: a library it forgot to name is missing now.
  case "${package}" in
    *.deb)
      apt-get install -yqq --no-install-recommends "${package}" >/tmp/apt.log 2>&1 || { cat /tmp/apt.log; fail "apt install"; }
      gui=/usr/bin/wordexact ;;
    *.tar.gz)
      apt-get install -yqq --no-install-recommends libx11-6 libxft2 libxcursor1 libxfixes3 libxinerama1 \
        libxrender1 libfontconfig1 >/dev/null 2>&1
      mkdir /opt/unpacked && tar -xzf "${package}" -C /opt/unpacked --strip-components=1
      # A directory with signs that mean something to the shell, sed or the desktop.
      local odd="/opt/a b&c|100%"
      /opt/unpacked/install.sh "${odd}" >/dev/null
      grep -qxF 'Exec="/opt/a b&c|100%%/bin/wordexact" %F' "${odd}/share/applications/wordexact.desktop" \
        || fail "the menu entry of an odd directory"
      /opt/unpacked/install.sh "${odd}" --remove >/dev/null
      [ -z "$(find "${odd}" -name '*wordexact*')" ] || fail "files are left in an odd directory"
      rm -r "${odd}"
      /opt/unpacked/install.sh >/dev/null
      gui=/root/.local/bin/wordexact ;;
  esac
  cli="${gui}-cli"
  ! ldd "${gui}" "${cli}" | grep 'not found' || fail "a library is missing"
  # Output is read whole before it is searched: `grep -q` would close the pipe early.
  local out
  out="$("${gui}" --version)" && [[ "${out}" == "wordexact "[0-9]* ]] || fail "--version: ${out}"
  out="$("${gui}" --help)" && [[ "${out}" == "Usage: wordexact "* ]] || fail "--help: ${out}"
  check "installed; $("${gui}" --version); all libraries found"

  apt-get install -yqq --no-install-recommends xvfb xdotool >/dev/null 2>&1
  Xvfb "${DISPLAY}" -screen 0 1024x768x24 -noreset >/dev/null 2>&1 &
  sleep 1
  printf '%s\n' '{"cmd":"insert_text","text":"First line.\n"}' '{"cmd":"save_wpd","path":"/tmp/letter.wpd"}' \
    | "${cli}" json >/dev/null
  cp /tmp/letter.wpd /tmp/before.wpd
  log=/tmp/gui.log
  "${gui}" --no-reveal-codes /tmp/letter.wpd >"${log}" 2>&1 &
  local pid=$! win=""
  for _ in $(seq 600); do
    win="$(xdotool search --onlyvisible --name 'letter.wpd' 2>/dev/null | head -1)" && [ -n "${win}" ] && break
    kill -0 "${pid}" 2>/dev/null || { cat "${log}"; fail "the program ended"; }
    sleep 0.1
  done
  [ -n "${win}" ] || fail "no window"
  sleep 2
  win="$(xdotool search --onlyvisible --name 'letter.wpd' | head -1)"
  # There is no window manager to give the window the keyboard.
  xdotool windowfocus --sync "${win}" mousemove 400 400 key ctrl+End
  xdotool type --delay 20 'Typed here, '
  xdotool key F6 type --delay 20 'bold'
  xdotool key ctrl+s
  for _ in $(seq 200); do cmp -s /tmp/letter.wpd /tmp/before.wpd || break; sleep 0.1; done
  sleep 0.5
  out="$("${cli}" inspect --wpd /tmp/letter.wpd)"
  [[ "${out}" == *'First line.[HRt]Typed here, [Bold On]bold'* ]] || { cat "${log}"; fail "the saved file: ${out}"; }
  check "opened a document, typed, saved; the file holds the text"
  "${cli}" export-pdf --wpd /tmp/letter.wpd --out /tmp/letter.pdf >/dev/null
  [ "$(head -c4 /tmp/letter.pdf)" = %PDF ] || fail "PDF"
  xdotool key ctrl+shift+F4
  wait "${pid}" || fail "the program ended with $?"
  check "exported a PDF; Shift+Ctrl+F4 ends the program with 0"

  # What the desktop needs: the file type, the menu entry, the description, the manual pages.
  apt-get install -yqq --no-install-recommends shared-mime-info desktop-file-utils libglib2.0-bin >/dev/null 2>&1
  local share; share="$(dirname "$(dirname "${gui}")")/share"
  update-mime-database "${share}/mime" >/dev/null 2>&1 || true
  cp /tmp/letter.wpd /tmp/no-extension
  for f in /tmp/letter.wpd /tmp/no-extension; do
    [ "$(gio info -a standard::content-type "${f}" | sed -n 's/.*content-type: //p')" = application/vnd.wordperfect ] \
      || fail "the type of ${f}"
  done
  desktop-file-validate "${share}/applications/wordexact.desktop" || fail "desktop entry"
  update-desktop-database "${share}/applications"
  out="$(gio mime application/vnd.wordperfect)"
  [[ "${out}" == *wordexact.desktop* ]] || fail "no program for the type: ${out}"
  local opt page
  page="$(gzip -dc "${share}/man/man1/wordexact.1.gz" | tr -d '\\')"
  for opt in $("${gui}" --help | grep -o '^ *--[a-z-]*'); do
    grep -qF -e "${opt}" <<<"${page}" || fail "${opt} is not in the manual page"
  done
  [ -s "${share}/doc/wordexact/licenses/THIRD_PARTY_LICENSES.txt" ] || fail "licence texts"
  check "WordPerfect files are recognised and open with it; manual page complete; licences there"

  case "${package}" in
    *.deb) apt-get purge -yqq wordexact >/dev/null 2>&1 ;;
    *) /opt/unpacked/install.sh --remove >/dev/null; rm -r /opt/unpacked ;;
  esac
  find / -xdev \( -path /proc -o -path /var -o -path /tmp -o -path /src \) -prune -o -name '*wordexact*' -print >/tmp/after
  [ ! -s /tmp/after ] || { cat /tmp/after; fail "files are left behind"; }
  check "removed without a trace"
}

if [ "${1:-}" = --inside ]; then inside "$2"; exit; fi

PACKAGE="$(realpath "${1:?usage: test_install.sh PACKAGE [IMAGE]...}")"; shift
[ $# -gt 0 ] || set -- debian:bookworm debian:trixie ubuntu:22.04 ubuntu:24.04
SRC="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
LOGS="$(mktemp -d)"
run() {
  # shellcheck disable=SC2086
  docker run --rm --init --name "${WX_CONTAINER_PREFIX:-wordexact_install}_$$_${1//[:\/]/_}" ${WX_DOCKER_ARGS:-} -e "DISPLAY=:$2" -v "${SRC}:/src:ro" -v "$(dirname "${PACKAGE}"):/pkg:ro" "$1" \
    bash /src/packaging/linux/test_install.sh --inside "/pkg/$(basename "${PACKAGE}")"
}
pids=()
for image in "$@"; do run "${image}" "$((${WX_DISPLAY:-99} + ${#pids[@]}))" >"${LOGS}/${image//[:\/]/_}" 2>&1 & pids+=("$!"); done
status=0 i=0
for image in "$@"; do
  if wait "${pids[i]}"; then echo "${image}: passed"; else echo "${image}: FAILED"; status=1; fi
  cat "${LOGS}/${image//[:\/]/_}"
  i=$((i + 1))
done
exit "${status}"
