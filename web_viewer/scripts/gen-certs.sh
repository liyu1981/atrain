#!/usr/bin/env bash
# Generate a local mkcert certificate covering localhost, the hostname and all
# non-loopback IPv4 addresses bound to this machine, into web_viewer/mkcerts/.
# Requires `mkcert` (https://github.com/FiloSottile/mkcert).
set -euo pipefail
cd "$(dirname "$0")/.."

if ! command -v mkcert >/dev/null 2>&1; then
  echo "mkcert not found; install it first (e.g. https://github.com/FiloSottile/mkcert)" >&2
  exit 1
fi

mkdir -p mkcerts
SANS=(localhost 127.0.0.1 ::1 "$(hostname)")
while IFS= read -r ip; do
  [ -n "$ip" ] && SANS+=("$ip")
done < <(ip -4 -o addr show scope global 2>/dev/null | awk '{print $4}' | cut -d/ -f1 | sort -u)

echo "Generating certificate for: ${SANS[*]}"
mkcert -key-file mkcerts/dev-key.pem -cert-file mkcerts/dev-cert.pem "${SANS[@]}"
echo "CA certificate (install/trust this on devices that access the dev server): $(mkcert -CAROOT)/rootCA.pem"
