#!/usr/bin/env bash
set -euo pipefail

install_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/mocks"

cat >"$tmp/mocks/bash" <<'MOCK'
#!/bin/sh
printf '%s\n' "$@" >"$MIRE_UP_ARGV"
MOCK
chmod +x "$tmp/mocks/bash"

MIRE_UP_ARGV="$tmp/argv" PATH="$tmp/mocks:/usr/bin:/bin" \
    /bin/bash "$install_dir/mire-up" --prefix "$tmp/prefix" --yes

printf '%s\n' \
    "$install_dir/install.sh" \
    --mireup \
    --prefix \
    "$tmp/prefix" \
    --yes >"$tmp/expected"
diff -u "$tmp/expected" "$tmp/argv"

echo "mire-up forwards the Mire install mode and user options"
