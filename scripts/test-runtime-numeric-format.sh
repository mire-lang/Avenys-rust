#!/bin/sh
set -eu

repository_directory=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
temporary_directory=$(mktemp -d "${TMPDIR:-/tmp}/avenys-runtime-numeric-format.XXXXXX")
trap 'rm -rf "$temporary_directory"' EXIT HUP INT TERM

# No -lm: the formatter is written without libm, and the link proves it.
${CC:-cc} -std=c11 -Wall -Wextra \
    -ffunction-sections -fdata-sections \
    -I"$repository_directory/src/runtime" \
    "$repository_directory/tests/runtime_numeric_format_smoke.c" \
    "$repository_directory/src/runtime/core/numeric_format.c" \
    -Wl,--gc-sections \
    -o "$temporary_directory/runtime-numeric-format-smoke"

"$temporary_directory/runtime-numeric-format-smoke"
