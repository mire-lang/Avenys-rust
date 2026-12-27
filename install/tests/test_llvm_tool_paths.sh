#!/usr/bin/env bash
set -euo pipefail

installer="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)/install.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/mocks" "$tmp/llvm/bin" "$tmp/prefix/bin"
ln -s "$(command -v mkdir)" "$tmp/mocks/mkdir"
ln -s "$(command -v ln)" "$tmp/mocks/ln"
printf '#!/bin/sh\nexit 0\n' >"$tmp/llvm/bin/opt"
printf '#!/bin/sh\nexit 0\n' >"$tmp/llvm/bin/llc"
chmod +x "$tmp/llvm/bin/opt" "$tmp/llvm/bin/llc"

helper="$(sed -n '/^ensure_llvm_tools() {/,/^}/p' "$installer")"
test -n "$helper"
INSTALL_HELPER="$helper" LLVM_ROOT="$tmp/llvm/bin" BIN_DIR="$tmp/prefix/bin" \
    PATH="$tmp/mocks" /bin/bash -c '
        SUDO=""
        log_error() { printf "%s\n" "$*" >&2; }
        eval "$INSTALL_HELPER"
        ensure_llvm_tools "$LLVM_ROOT"
        test -L "$BIN_DIR/opt"
        test -L "$BIN_DIR/llc"
        test -x "$BIN_DIR/opt"
        test -x "$BIN_DIR/llc"
    '

echo "installer exposes versioned opt and llc in its bin directory"
