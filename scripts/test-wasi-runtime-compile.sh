#!/bin/sh
set -eu

repository_directory=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
wasi_sdk_path=${WASI_SDK_PATH:-}

if [ -z "$wasi_sdk_path" ] || [ ! -x "$wasi_sdk_path/bin/clang" ]; then
    printf 'WASI_SDK_PATH must point to an installed WASI SDK.\n' >&2
    exit 2
fi

temporary_directory=$(mktemp -d "${TMPDIR:-/tmp}/avenys-wasi-runtime.XXXXXX")
trap 'rm -rf "$temporary_directory"' EXIT HUP INT TERM

compile_wasi_source() {
    source_file=$1
    object_name=$2
    "$wasi_sdk_path/bin/clang" \
        --target=wasm32-wasip1 \
        --sysroot="$wasi_sdk_path/share/wasi-sysroot" \
        -std=c11 -Wall -Wextra \
        -I"$repository_directory/src/runtime" \
        -c "$source_file" -o "$temporary_directory/$object_name"
}

compile_wasi_source "$repository_directory/src/runtime/std/streams/streams.c" runtime_streams.o
compile_wasi_source "$repository_directory/src/runtime/std/input/input.c" runtime_input.o
compile_wasi_source "$repository_directory/src/runtime/std/output/output.c" runtime_output.o
compile_wasi_source "$repository_directory/src/runtime/std/error/error.c" runtime_error.o
compile_wasi_source "$repository_directory/src/runtime/memory/safety/safety_minimal.c" runtime_safety.o
compile_wasi_source "$repository_directory/src/runtime/memory/allocator/managed.c" runtime_managed.o
compile_wasi_source "$repository_directory/src/runtime/memory/allocator/managed_minimal.c" runtime_managed_minimal.o
compile_wasi_source "$repository_directory/src/runtime/core/time.c" runtime_time.o
compile_wasi_source "$repository_directory/src/runtime/core/machine.c" runtime_machine.o
compile_wasi_source "$repository_directory/src/runtime/core/startup.c" runtime_startup.o
compile_wasi_source "$repository_directory/src/runtime/core/thread.c" runtime_thread.o
compile_wasi_source "$repository_directory/src/runtime/core/font.c" runtime_font.o
compile_wasi_source "$repository_directory/src/runtime/core/websocket.c" runtime_websocket.o
compile_wasi_source "$repository_directory/src/runtime/collections/vec/vecs.c" runtime_vecs.o
compile_wasi_source "$repository_directory/src/runtime/collections/map/maps.c" runtime_maps.o
compile_wasi_source "$repository_directory/src/runtime/collections/map/maps_internal.c" runtime_maps_internal.o
compile_wasi_source "$repository_directory/src/runtime/core/math.c" runtime_math.o
compile_wasi_source "$repository_directory/src/runtime/core/mire_types.c" runtime_mire_types.o
compile_wasi_source "$repository_directory/src/runtime/core/strings.c" runtime_strings.o
compile_wasi_source "$repository_directory/src/runtime/core/strings_minimal.c" runtime_strings_minimal.o

printf 'The standard streams, the safety checks, the full/minimal allocators, the machine primitives, the startup capture, the thread, the font, the websocket handshake, the timing, the vector/map collections, the full/minimal strings, the math, and the Maybe/Result modules compiled successfully for WASI.\n'
