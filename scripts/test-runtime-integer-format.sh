#!/bin/sh
set -eu

repository_directory=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
temporary_directory=$(mktemp -d "${TMPDIR:-/tmp}/avenys-runtime-integer-format.XXXXXX")
trap 'rm -rf "$temporary_directory"' EXIT HUP INT TERM

${CC:-cc} -std=c11 -Wall -Wextra \
    -ffunction-sections -fdata-sections \
    -I"$repository_directory/src/runtime" \
    "$repository_directory/tests/runtime_integer_format_smoke.c" \
    "$repository_directory/src/runtime/core/strings.c" \
    "$repository_directory/src/runtime/memory/allocator/managed.c" \
    "$repository_directory/src/runtime/core/numeric_format.c" \
    -Wl,--gc-sections \
    -o "$temporary_directory/runtime-integer-format-smoke"

"$temporary_directory/runtime-integer-format-smoke"
