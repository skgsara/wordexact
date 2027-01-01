#!/bin/sh
# Prepare apt in a clean container. Only needed on machines whose proxy tunnels HTTPS but refuses
# plain HTTP (WX_APT_HTTPS=1, CA bundle at /etc/ssl/certs/ca-certificates.crt); otherwise does nothing.
set -eu
[ "${WX_APT_HTTPS:-}" = 1 ] || exit 0
find /etc/apt \( -name '*.list' -o -name '*.sources' \) -exec sed -i 's|http://|https://|g' {} +
cat >/etc/apt/apt.conf.d/99proxy <<CONF
Acquire::https::Proxy "${https_proxy:-}";
Acquire::https::CAInfo "${WX_CA:-/etc/ssl/certs/ca-certificates.crt}";
Acquire::Retries "3";
CONF
