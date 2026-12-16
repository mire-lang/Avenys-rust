#!/bin/sh
set -eu

repository_directory=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
temporary_directory=$(mktemp -d "${TMPDIR:-/tmp}/avenys-runtime-map-growth.XXXXXX")
trap 'rm -rf "$temporary_directory"' EXIT HUP INT TERM

${CC:-cc} -std=c11 -Wall -Wextra \
    -ffunction-sections -fdata-sections \
    -I"$repository_directory/src/runtime" \
    "$repository_directory/tests/runtime_map_growth_smoke.c" \
    "$repository_directory/src/runtime/collections/map/maps.c" \
    "$repository_directory/src/runtime/collections/map/maps_internal.c" \
    "$repository_directory/src/runtime/memory/allocator/managed.c" \
    -Wl,--gc-sections \
    -o "$temporary_directory/runtime-map-growth-smoke"

# The limit on the size of the address space is what makes the failure of
# the growth happen: the request is large enough for two of the three
# blocks of the map and too large for the third.
ulimit -v 102400 2>/dev/null || true

"$temporary_directory/runtime-map-growth-smoke"
