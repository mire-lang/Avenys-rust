# WebAssembly and WASI Support

> Compiling Mire programs to WebAssembly via WASI Preview 1.

Version: **4.4.49**
Status: **Stable**
Date: **2026-11-29**

---

## Overview

Avenys supports compiling Mire programs to **WebAssembly (Wasm)** via the **WASI Preview 1** imports. This enables Mire programs to run in any WASI-compatible runtime (Wasmtime, Wasmer, Node.js, etc.).

The compiler has no WASI platform layer of its own. What it has is the runtime,
and the runtime's standard streams reach the host through the WASI imports
directly: `fd_write` and `fd_read` from `wasi_snapshot_preview1`.

---

## Target Triple

```bash
mire build src/main.mire --target wasm32-wasip1 --release -O3
```

The `wasm32-wasip1` triple selects the WASI variants of the runtime's stream,
machine and thread modules, and the WASI-specific linker flags.

---

## WASI Platform

### What the runtime provides

| Service | WASI Call | Runtime symbol |
|---------|-----------|----------------|
| Write to stdout or stderr | `fd_write` | `rt_stream_write` |
| Read from stdin | `fd_read` | `rt_stream_read` |

A WebAssembly program cannot ask whether input is waiting: the host decides
when the program runs, and there is nothing to poll. So `rt_stream_available`,
`rt_stream_wait` and `rt_stream_is_tty` answer `-1` there.

The machine module answers the same questions from the host: the clock, the
processor count and the entropy come from WASI where WASI has them.

### What the platform layer does not provide there

The platform layer lives in the Mire standard library and reaches the host
through the C library. The categories that need a host the C library does not
have — processes, sockets, Unix-domain sockets — do not link under WASI:
`fork`, `socket` and `bind` are not in the C library there. See [The platform
layer](../pal/README.md).

---

## Compilation Flow

```
Source ---> LLVM IR (@target wasm32-wasip1)

opt (O0-O3) --> llc -> .wasm

wasm-ld --> .wasm (or wasm-ld --target=wasm32-wasip1)
```

### Linker

The WASI target uses `wasm-ld` with WASI imports:
- `wasi_snapshot_preview1` module imported for `fd_write`, `fd_read`,
  `clock_time_get`, `random_get`
- No dynamic linking - all WASI functions are imported by name

---

## Runtime Behavior

### Memory Model

- Linear memory (`i64` address space) - no GC in Wasm
- Mire managed strings are allocated via `malloc` -> freed via `free`
- No `weak` or `extern_weak` references (Wasm limitation)

### Imports

The generated Wasm imports from `wasi_snapshot_preview1`:
- `fd_write` - standard output and standard error
- `fd_read` - standard input
- `clock_time_get` - high-resolution time
- `random_get` - cryptographically secure random

### Exports

The Wasm binary exports:
- `_start` - WASI entry point
- `_initialize` - WASI initialization (if applicable)
- All public Mire functions as `@_name` symbols

---

## Limitations

| Feature | Status |
|---------|--------|
| WASI Preview 1 | Stable |
| WASI Preview 2 | Not yet |
| File I/O | Not yet (resource-bearing) |
| Networking | Not yet |
| Process spawning | Not yet |
| Threads | Not yet (Wasm threads proposal) |
| Dynamic linking | Not yet |
| GC / GC pointers | Not yet |
| Multiple memories | Not yet |

---

## Running Wasm

### Wasmtime

```bash
wasmtime bin/release/main.wasm
```

### Wasmer

```bash
wasmer run bin/release/main.wasm
```

### Node.js

```bash
node bin/release/main.wasm
```

---

## Native and WASI

| Aspect | Native (Linux) | WASI |
|--------|----------------|------|
| File I/O | `openat` / `read` / `write` | `fd_read` / `fd_write` |
| Process | `fork` / `execve` | Not yet |
| Sockets | `socket` / `connect` | Not yet |
| Random | `/dev/urandom` | `random_get` |
| Time | `clock_gettime` | `clock_time_get` |
| Threads | `pthread` | Not yet |
| Environment | `environ` | Not yet |
| Handles | a slot in the handle table | Not yet |

---

## Related

- [The platform layer](../pal/README.md)
- [Compiler CLI](../cli/README.md)
- [Runtime Configuration](../rt/README.md)
- [Avenys Documentation Index](../README.md)

---

## License

GNU General Public License v3.0
