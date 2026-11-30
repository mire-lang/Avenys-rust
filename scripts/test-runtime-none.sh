#!/bin/sh
set -eu

repository_directory=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
temporary_directory=$(mktemp -d "${TMPDIR:-/tmp}/avenys-runtime-none.XXXXXX")
trap 'rm -rf "$temporary_directory"' EXIT HUP INT TERM

compiler=${MIRE_BIN:-"$repository_directory/target/release/mire"}
fixtures="$repository_directory/scripts/fixtures"

# A freestanding binary: no runtime, no PAL, no start files, no C library.
# The entry point comes from a [c] source, because without a C runtime there
# is nothing else to hand control to the program.
"$compiler" build "$fixtures/freestanding_smoke.mire" \
    --release --runtime none --nostartfiles --nostdlib --security-mode open \
    --c-source "$fixtures/freestanding_start.c" \
    -o "$temporary_directory/freestanding"

set +e
"$temporary_directory/freestanding"
freestanding_status=$?
set -e

if [ "$freestanding_status" -ne 7 ]; then
    printf 'Freestanding smoke test failed: the program exited with %s, expected 7.\n' \
        "$freestanding_status" >&2
    exit 1
fi

# No dynamic loader and no C library: the binary carries no interpreter and
# resolves nothing at run time.
if readelf -l "$temporary_directory/freestanding" 2>/dev/null | grep -q 'INTERP'; then
    printf 'Freestanding smoke test failed: the binary has a dynamic interpreter.\n' >&2
    exit 1
fi

if nm -u "$temporary_directory/freestanding" 2>/dev/null | grep -q .; then
    printf 'Freestanding smoke test failed: the binary has unresolved symbols.\n' >&2
    nm -u "$temporary_directory/freestanding" >&2
    exit 1
fi

printf 'A freestanding binary builds, runs, and carries no external dependency.\n'

# The tier contract is reported before the link. A program that reaches for
# the PAL has to bring the symbol itself; a program that prints needs the C
# library. Both are refused with a message that names the tier, rather than
# with an undefined symbol from the linker.
for fixture in freestanding_pal_smoke freestanding_runtime_smoke; do
    set +e
    "$compiler" build "$fixtures/$fixture.mire" \
        --release --runtime none --nostartfiles --nostdlib --security-mode open \
        -o "$temporary_directory/$fixture" >"$temporary_directory/$fixture.log" 2>&1
    contract_status=$?
    set -e

    if [ "$contract_status" -eq 0 ]; then
        printf 'Freestanding contract test failed: %s built without a runtime.\n' \
            "$fixture" >&2
        exit 1
    fi

    if ! grep -q 'freestanding' "$temporary_directory/$fixture.log"; then
        printf 'Freestanding contract test failed: %s did not report the tier.\n' \
            "$fixture" >&2
        sed -n '1,8p' "$temporary_directory/$fixture.log" >&2
        exit 1
    fi
done

printf 'The freestanding tier reports a program that needs the runtime or the PAL.\n'

# The way out: a program that implements the PAL symbol itself. The symbol
# comes from a [c] source, so the freestanding build links.
"$compiler" build "$fixtures/freestanding_pal_smoke.mire" \
    --release --runtime none --nostartfiles --nostdlib --security-mode open \
    --c-source "$fixtures/freestanding_own_pal.c" \
    -o "$temporary_directory/freestanding-own-pal"

set +e
"$temporary_directory/freestanding-own-pal"
own_pal_status=$?
set -e

if [ "$own_pal_status" -ne 0 ]; then
    printf 'Freestanding PAL smoke test failed: the program exited with %s, expected 0.\n' \
        "$own_pal_status" >&2
    exit 1
fi

printf 'A freestanding program that implements the PAL symbol itself builds and runs.\n'
