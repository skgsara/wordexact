#!/bin/sh
# Install or remove wordexact: ./install.sh [--remove] [DIRECTORY]
# Without a directory: ~/.local, for the person who runs it.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
remove='' prefix=''
for arg in "$@"; do
  case "${arg}" in
    --remove) remove=1 ;;
    *[\"\\\`\$]*) echo "The path may not have quotes, \\, \` or \$ in it." >&2; exit 2 ;;
    /?*) prefix="${arg}" ;;
    *) echo "Give the full path of the directory." >&2; exit 2 ;;
  esac
done
prefix="${prefix:-${HOME:?}/.local}"

cd "${here}"
# Everything in the package, by name: nothing else is touched.
find bin share -type f | while IFS= read -r file; do
  if [ -n "${remove}" ]; then
    rm -f "${prefix:?}/${file:?}"
  else
    mkdir -p "${prefix}/$(dirname "${file}")"
    install -m "$([ "${file%%/*}" = bin ] && echo 755 || echo 644)" "${file}" "${prefix}/${file}"
  fi
done
if [ -n "${remove}" ]; then
  # Our own directories, deepest first; rmdir leaves one that holds anything else.
  find share/doc/wordexact -depth -type d | while IFS= read -r dir; do
    rmdir "${prefix:?}/${dir:?}" 2>/dev/null || true
  done
  echo "Removed from ${prefix}."
else
  # The desktop's menu may not have ${prefix}/bin on its search path.
  # Signs that mean something to sed, and % to the desktop, are marked.
  quoted="$(printf '%s' "${prefix}" | sed 's/[&|]/\\&/g; s/%/%%/g')"
  sed "s|^Exec=wordexact|Exec=\"${quoted}/bin/wordexact\"|" share/applications/wordexact.desktop \
    >"${prefix}/share/applications/wordexact.desktop"
  echo "Installed in ${prefix}. Start it with ${prefix}/bin/wordexact or from the desktop's menu."
fi
refresh() { if command -v "$1" >/dev/null 2>&1; then "$@" >/dev/null 2>&1 || true; fi; }
refresh update-desktop-database "${prefix}/share/applications"
refresh update-mime-database "${prefix}/share/mime"
refresh gtk-update-icon-cache -q -t "${prefix}/share/icons/hicolor"
