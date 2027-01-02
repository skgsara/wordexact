#!/usr/bin/env bash
# Check released Linux programs: the newest glibc symbol they need, and the libraries they load.
#
#   packaging/linux/check_elf.sh <MAX_GLIBC> <PROGRAM>...
set -euo pipefail
MAX="$1"; shift
# Everything a desktop with X11 has. No Pango, Cairo, GLib or C++ runtime may slip in.
ALLOWED='^(ld-linux.*|libc|libm|libdl|libpthread|librt|libgcc_s|libX11|libXext|libXft|libXinerama|libXcursor|libXrender|libXfixes|libfontconfig|libfreetype|libz)\.so\.[0-9]+$'
status=0
for prog in "$@"; do
  newest="$(readelf -W --dyn-syms "${prog}" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1)"
  libs="$(readelf -Wd "${prog}" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')"
  echo "${prog}: needs glibc ${newest}; ${libs//$'\n'/ }"
  if [ "$(printf '%s\n%s\n' "${newest}" "${MAX}" | sort -V | tail -1)" != "${MAX}" ]; then
    echo "ERROR: ${prog} needs glibc ${newest}, the limit is ${MAX}" >&2; status=1
  fi
  if bad="$(grep -vE "${ALLOWED}" <<<"${libs}")"; then
    echo "ERROR: ${prog} loads libraries that are not on the list: ${bad}" >&2; status=1
  fi
  if readelf -W --dyn-syms "${prog}" | awk '$7 != "UND"' | grep -E ' FT_'; then
    echo "ERROR: ${prog} exports FreeType's symbols" >&2; status=1
  fi
done
exit "${status}"
