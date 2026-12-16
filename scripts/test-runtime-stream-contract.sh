#!/bin/sh
set -eu

repository_directory=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
temporary_directory=$(mktemp -d "${TMPDIR:-/tmp}/avenys-runtime-stream-contract.XXXXXX")
trap 'rm -rf "$temporary_directory"' EXIT HUP INT TERM

${CC:-cc} -std=c11 -Wall -Wextra \
    -ffunction-sections -fdata-sections \
    -I"$repository_directory/src/runtime" \
    "$repository_directory/tests/runtime_stream_contract_smoke.c" \
    "$repository_directory/src/runtime/std/streams/streams.c" \
    "$repository_directory/src/runtime/std/error/error.c" \
    -Wl,--gc-sections \
    -o "$temporary_directory/runtime-stream-contract-smoke"

"$temporary_directory/runtime-stream-contract-smoke"
