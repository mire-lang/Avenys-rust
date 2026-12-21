# The platform layer

> The platform layer lives in the Mire standard library, not in the compiler.

Version: **4.4.59**
Status: **Stable**
Date: **2026-12-09**

---

## Overview

The **platform layer** is the set of services a program uses to reach the
host: the filesystem, the processes, the sockets, the clock, the environment,
the secrets, the hashes and the encodings.

It is written in Mire, in the standard library, under `mire/src/pal/`. One file
per category, and a category is a namespace:

```mire
load mire::pal::fs
load mire::pal::proc

pub fn main: () {
    if fs::exists("owl.toml") {
        set out = proc::capture("git" ["rev-parse" "HEAD"])
    }
}
```

A `load` binds the namespace of the last path segment, so `load mire::pal::fs`
binds the name `fs` and the calls are `fs::exists(path)`.

The compiler itself no longer carries a platform layer. There is no `pal_*`
symbol in the runtime, no `src/pal/` directory, and no `pal` link library.
What the runtime still provides is the **runtime** — the language's own
services: the managed allocator, the string helpers, the collections, the
standard streams, the panic hook. Those symbols are named `rt_*` and live in
`src/runtime/`.

---

## The two halves

| | platform layer | runtime |
|---|----------------|---------|
| where | `mire/src/pal/` (the standard library) | `src/runtime/` (the compiler) |
| language | Mire | C |
| symbols | Mire functions over libc | `rt_*` |
| reached by | `load mire::pal::<category>` | linked automatically |
| names | `fs::exists` | `rt_managed_from_slice` |

The platform layer calls libc through `extern fn ... lib "c"` declarations that
live in one place, `mire/src/pal/host.mire`. The runtime symbols it reaches —
the managed allocator and the byte accessors — are declared beside them, so
the layer's own surface is one file.

---

## The categories

| category | what it covers |
|----------|----------------|
| `mire::pal::sbx` | the sandbox policy: `reason::allowed`, `reason::no::root`, `reason::absolute`, `reason::escape`, `reason::traversal`, `reason::symlink`, `set::root`, `root`, `set::tool::home`, `tool::home`, `set::unsafe`, `unsafe::depth`, `reason`, `reason::text`, `detail`, `permit`, `permit::or::error` |
| `mire::pal::err` | the last error: `last`, `last::message`, `text` |
| `mire::pal::backend` | the backend registry: `register` |
| `mire::pal::mem` | the heap and the memory counters: `alloc`, `realloc`, `free`, `reserve`, `release`, `total`, `available`, `process`, `process::bytes`, `format` |
| `mire::pal::secure` | the wiped heap: `alloc`, `free` |
| `mire::pal::root` | the directory capability: `open`, `close`, `remove` |
| `mire::pal::file` | the file capability: `open`, `read`, `write`, `seek`, `size`, `close` |
| `mire::pal::dir` | the directory capability: `open`, `open::path`, `next::name`, `close` |
| `mire::pal::fs` | the host filesystem: `exists`, `mkdir`, `rmdir`, `unlink`, `remove`, `read::file`, `read::text`, `write`, `ext`, `dir`, `name`, `is::file`, `copy`, `move`, `chmod` |
| `mire::pal::proc` | the processes: `spawn::wait`, `capture::stdout`, `capture::stderr`, `merge::stderr`, `last::exit`, `last::exit::status`, `capture`, `capture::in`, `capture::merged`, `start`, `start::in`, `start::merged`, `spawn`, `create`, `stdin`, `stdout`, `stderr`, `close`, `close::child`, `wait`, `wait::child`, `kill`, `kill::child`, `shell::status`, `shell::run::status`, `shell`, `shell::run`, `poll`, `take`, `cancel` |
| `mire::pal::process` | the process itself: `exit` |
| `mire::pal::stdin` | the standard input: `read`, `available`, `wait`, `is::tty` |
| `mire::pal::tty` | the controlling terminal: `read::line` |
| `mire::pal::stdio` | the standard streams: `write`, `error`, `clear::error` |
| `mire::pal::io` | the diagnostics output: `print::err` |
| `mire::pal::env` | the environment: `get`, `all`, `cwd`, `args`, `chdir` |
| `mire::pal::socket` | the sockets: `tcp`, `udp`, `connect`, `send`, `recv`, `close` |
| `mire::pal::listener` | the listeners: `tcp`, `udp`, `bind`, `adopt`, `accept`, `send`, `recv`, `close` |
| `mire::pal::unix` | the Unix-domain sockets: `stream`, `connect`, `bind` |
| `mire::pal::channel` | the channels: `create`, `send`, `recv`, `wait`, `close` |
| `mire::pal::secret` | the secret keys: `ed25519`, `x25519`, `create`, `public::key`, `sign`, `bytes`, `close` |
| `mire::pal::pubkey` | the public keys: `verify`, `bytes`, `close`, `from::bytes`, `from::pem`, `verify::b64`, `verify::file` |
| `mire::pal::hash` | the digests: `sha256::bytes`, `sha512::bytes`, `sha256`, `sha512`, `sha256::hex`, `sha512::hex`, `sha256::file::hex`, `sha512::file::hex` |
| `mire::pal::encode` | the encodings: `base64`, `base64::decode`, `hex`, `hex::decode` |
| `mire::pal::random` | the entropy: `fill`, `byte` |
| `mire::pal::thread` | the shared cells: `atomic::new::i64`, `atomic::new::f64`, `atomic::load::i64`, `atomic::load::f64`, `atomic::store::i64`, `atomic::store::f64` |
| `mire::pal::time` | the clock: `now::ms`, `now::ns`, `monotonic::ns`, `mark`, `unix::ms`, `unix::ns`, `process::ns` |
| `mire::pal::cpu` | the processors: `count`, `time::ms`, `snapshot` |

The exact signatures are in the files themselves:
`mire/src/pal/*.mire`.

---

## Handles

A handle is an `i64`. It names a slot of a fixed table of 4096 slots, and
carries the generation that slot was given when the handle was made:

```text
handle = generation * 65536 + (slot + 1)
```

The slot says *which* resource, the generation says *which* one. A handle that
outlives its resource names a slot whose generation has moved on, so it is
recognised as dead rather than standing for whatever the slot holds now. The
table is fixed, the way the C platform layer had one: a program that wants more
resources than the table has slots is told so instead of being given a handle
that cannot be checked.

Behind the slot is a block, and the block says what kind of resource it is, so
a socket cannot be passed where a file belongs. Its second word is the magic
number, and a block whose second word is not the magic number is not a handle
at all.

| kind | value | category |
|------|-------|----------|
| root | 1 | `root` |
| file | 2 | `file` |
| dir | 3 | `dir` |
| socket | 4 | `socket` |
| listener | 5 | `listener` |
| channel | 6 | `channel` |
| proc | 7 | `proc` |
| secret | 8 | `secret` |
| pubkey | 9 | `pubkey` |

A handle of `0` is the null handle, and it is what a failed call returns.

---

## The sandbox

Every absolute-path entry point consults the sandbox before it reaches the
kernel. The policy is written in Mire, in `mire::pal::sbx`, and it is
advisory in the way a language-level policy always is: a program that declares
its own `extern fn ... lib "c"` can call the kernel anyway. The capability API
is the answer to that, because it does not name an absolute path at all.

### Two roots

| Root | Source | Purpose |
|------|--------|---------|
| Sandbox root | the working directory, captured before the program runs | the project |
| Tool home | `sbx::set::tool::home(path)`, opt-in | one extra writable subtree, e.g. `~/.owl` |

They are separate on purpose. Folding the home directory into the main root
would hand every program in every project write access to all of it. The tool
home is granted only to the program that asks for it, only for that one
directory, and never from the environment — a project must not be able to widen
its own sandbox by exporting a variable.

The grant authorises no execution. It says a directory is writable; what runs
is a separate question, and the shell answers it: `proc::shell` is refused
unless the program has opened an unsafe scope.

### The stages

1. **Lexical** — join a relative path onto a root, then normalise `.` and `..`
   textually. An underflow past `/` is a denial on the text, not on the
   filesystem.
2. **Prefix** — the normalised path must be the root or sit under `root/`. The
   separator is required, so `/rootX` is not under `/root`.
3. **Symlink** — the deepest *existing* ancestor is resolved and the prefix
   test repeats. This catches a link inside the root pointing at `/etc`, which
   stage 1 cannot see.

The working directory is captured by the runtime before the program runs
(`rt_capture_startup_cwd`), so the sandbox root is the directory the process
was started in and not the directory the program happens to be in when it asks.

### The API

```mire
load mire::pal::sbx

set path = "."

sbx::set::root(path)        // NULL denies every absolute path
sbx::root()                // the current root
sbx::set::tool::home(path) // NULL revokes; the default is no grant
sbx::tool::home()          // the current grant
sbx::permit(path)          // would this be allowed now?
sbx::reason()              // valid after a denial
sbx::reason::text()
sbx::detail()              // the path that was denied
```

### What this is not

A policy on *paths*, not a jail. It does not stop a process that already holds
a descriptor, does not constrain the network, and is not a substitute for
dropped privileges. For a tree you did not build, the capability API
(`root::open` + `file::open`) is stronger still, because it resolves each
component with `O_NOFOLLOW` and refuses to walk out of the root.

---

## The capability API

The capability API reaches a file without naming an absolute path. A `root`
handle names a directory; a `file` or a `dir` handle is opened relative to it.

```mire
load mire::pal::root
load mire::pal::file

set root = root::open("src")
set file = file::open(root "main.mire" 0 :i32)
```

Each component is opened with `openat` and `O_NOFOLLOW|O_DIRECTORY`, so a
symlink is never traversed and `..` is refused rather than resolved. Removing
a file goes through `unlinkat` on the root handle.

---

## The ownership rules

- A `str` a platform call returns is owned by the caller. The caller does not
  free it, and the runtime does not free it twice.
- A string read out of a global has to be copied before it is handed on
  (`str::copy`), because reading it moves it.
- A handle is owned by the caller until the matching `close`.
- A `file::read` writes into a buffer the caller provides, and returns the
  number of bytes read.

---

## The security allowlist

A consumer whose manifest says `mode = "strict"` must allowlist every foreign
symbol it reaches — **including the ones the standard library reaches**. The
allowlist is checked for the loaded modules too, so a consumer that loads
`mire::pal::fs` must allowlist the libc symbols that `mire::pal::fs` uses.

Those symbols are the `extern fn ... lib "c"` declarations in
`mire/src/pal/host.mire`, plus the runtime bindings the platform layer uses:
`rt_managed_from_slice`, `rt_managed_from_cstr`, `rt_read_u8`, `rt_read_u64`,
`rt_write_u8`, `rt_write_u64`, `rt_ptr_add`, `rt_startup_cwd`, `rt_f64_to_string`,
`rt_f32_to_string`, `rt_format_f64`, `rt_format_f32`.

The allowlist patterns support a `*` suffix (`rt_*` matches `rt_panic_loc`).
The `extern_libs` list must contain `"c"`.

---

## The WASI target

A WebAssembly program reaches the host through the WASI preview 1 imports.
The runtime's stream, machine and thread modules have WASI variants. The
platform layer's host-only categories — processes, sockets, Unix-domain
sockets — do not link under WASI: the C library there has no `fork`, no
`socket` and no `bind`.

See [WASI](../wasm/README.md) for the import table.

---

## Tests

The platform layer is covered end-to-end from Mire, against the real
filesystem and a real `/bin/sh`, by the standard library's own suite:

```bash
cd ../mire && mire test tests --lib-dir ..
```

The sandbox policy is pinned by `tests/FFI/mod.mire` in the compiler checkout:
a path is refused until the tool home is authorised, authorising one home does
not open a second, `..` out of an authorised home is still refused, a sibling
sharing a string prefix is not treated as under it, and revoking restores the
denial.

---

## Related

- [Runtime Configuration](../rt/README.md)
- [Mire ABI](../abi/README.md)
- [Avenys Documentation Index](../README.md)

---

## License

GNU General Public License v3.0
