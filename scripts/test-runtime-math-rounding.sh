#!/bin/sh
set -eu

repository_directory=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
temporary_directory=$(mktemp -d "${TMPDIR:-/tmp}/avenys-runtime-math-rounding.XXXXXX")
trap 'rm -rf "$temporary_directory"' EXIT HUP INT TERM

# No -lm: the rounding functions are written without libm, and the link
# proves it. The other functions in math.c are libm's, and the linker drops
# them because the test calls none of them.
${CC:-cc} -std=c11 -Wall -Wextra \
    -ffunction-sections -fdata-sections \
    -I"$repository_directory/src/runtime" \
    -I"$repository_directory/src/pal" \
    "$repository_directory/tests/runtime_math_rounding_smoke.c" \
    "$repository_directory/src/runtime/core/math.c" \
    -Wl,--gc-sections \
    -o "$temporary_directory/runtime-math-rounding-smoke"

"$temporary_directory/runtime-math-rounding-smoke"
