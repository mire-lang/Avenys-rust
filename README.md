# Avenys v4.4.60

**A compiled, ownership-aware systems language with an LLVM backend.**

Avenys is a statically typed programming language designed for clarity and control.
It gives you structs, enums, generics, closures, pattern matching, and a borrow
checker that tracks ownership at compile time - no garbage collector, no runtime
overhead beyond what you ask for.

The compiler, Avenys (mire), translates Mire source through a multi-stage pipeline into
native binaries via LLVM. It ships with Owl (package manager/build tool) and Kioto, 
a standard library covering strings, collections, math, filesystem, processes, and more.

## Installation

### 1) Quick install with mireup (recommended)

```bash
curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --mireup
```

The repository also provides a local `install/mire-up` wrapper for the same
Linux quick-install mode. Bash and Zsh completion helpers for `mire` and
`mire-up` are in `completions/` and `install/completions/`; source the helper
for your shell to enable them. The Bash helpers read the shell's completion
variables directly and do not require the `bash-completion` package. To make
the wrapper available as `mire-up`, put it on `PATH` (for example, symlink it
into `~/.local/bin/`). For Zsh, install
the helper files as `_mire` and `_mire-up` in a directory on `fpath`, then run
`autoload -Uz compinit && compinit`.

### 2) Interactive installation (choose what to install)

```bash
curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --interactive
```

When prompted, enter numbers like `1 2 3` or `1,2,3`:
```
1) Avenys (mire compiler)
2) owl (package manager)
3) kioto (library)
4) sdl (library)
5) sqlite (library)
6) wasm (library)
```

### 3) Install from source (full build)

```bash
curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/install.sh | bash -s -- --from-source
```

The installer auto-detects permissions - if run with `sudo` it installs to `/usr/local/bin/`, otherwise to `~/.local/bin/`. 
It always uses `owl install` for libraries and configures the MOR registry automatically.

**Supported architectures:** x86_64, aarch64 (riscv64 is compatible but must be built by hand).

## Uninstallation

To completely remove the Mire toolchain (compiler, owl, libraries, and configuration):

Interactive uninstall (prompts for confirmation):

```bash
curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/uninstall.sh | bash
```

Force uninstall everything without prompts:

```bash
curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/uninstall.sh | bash -s -- --force
```

Dry run to see what would be removed:

```bash
curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/uninstall.sh | bash -s -- --dry-run
```

Keep libraries (~/.owl/libs, ~/.mire) but remove binaries and config:

```bash
curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/uninstall.sh | bash -s -- --keep-libs
```

Keep configuration (~/.owl/config.toml, registry) but remove binaries and libs:

```bash
curl -fsSL https://raw.githubusercontent.com/mire-lang/Avenys-rust/main/install/uninstall.sh | bash -s -- --keep-config
```

The uninstaller removes:
- Binaries: `mire` and `owl` from `$PREFIX/bin/`
- Libraries: `$PREFIX/lib/mire/`, `~/.owl/libs/`, `~/.mire/`
- Configuration: `~/.owl/config.toml`, `~/.owl/reg/`, `~/.owl/cache/`
- PATH entries from shell profiles (`.bashrc`, `.zshrc`, `.profile`)

## Quick Start

```bash
# Create a new project (uses src/ directory)
owl new myproject
cd myproject
owl run
```

```mire
pub fn main: () {
    use dasu("Hello from Mire!")
}
```

## Important: Always Use owl CLI

**Always use `owl` CLI (package manager). Never use `mire` CLI directly except for compiler development.**

| Task | Use this |
|------|----------|
| Create project | `owl new myproject` |
| Build | `owl build` |
| Run | `owl run` |
| Test | `owl test` |
| Check | `owl check` |
| Dependencies | `owl load <name>` or `owl install <name>` |

### `owl run` vs `mire run` — Equivalence

Owl wraps the compiler and injects the correct library search paths, config,
and security policy so your project "just works." The table below shows the
exact `mire` command that `owl run` expands to, so you can run the compiler
manually when you need to (debugging a build, CI without Owl, etc.).

Assume a project at `~/myproject` with:
- `owl.toml` in `~/myproject/`
- source in `~/myproject/src/`
- tests in `~/myproject/tests/`
- libraries installed under `~/.owl/libs/` (the default)

```bash
# What `owl run` does internally (normalized compiler config at bin/.cache/mire-config.toml)
mire run --config ~/myproject/bin/.cache/mire-config.toml

# Full manual equivalent (no owl.toml required)
mire run src/main.mire \
  --lib-dir ~/.owl/libs \
  --lib-dir ~/myproject/bin/debug/deps \
  --config <(cat <<'EOF'
[project]
name = "myproject"
version = "0.1.0"
entry = "src/main.mire"

[build]
compiler = "mire"
profile = "debug"
opt-level = 0
artifact = "bin"
runtime = "minimal"
target = "x86_64-unknown-linux-gnu"
panic = "abort"
incremental = true
debug-info = true

[paths]
source = "src"
test = "tests"
bin = "bin/debug"
cache = "bin/.cache"
generated = "bin/.cache/generated"

[cfg]
lock = 1
"update@lock" = "Build"
EOF
)

# Key flags you usually need when running mire directly:
#   --lib-dir ~/.owl/libs        # owl's library store (kioto, mire, sdl, etc.)
#   --lib-dir <project>/bin/debug/deps  # lockfile-resolved deps (owl writes this)
#   --config <path>              # Owl-generated TOML (see `owl build --print-config`)
#   --runtime minimal            # Required for tests and stdlib
#   --artifact bin               # Default; use 'shared' for .so export
#   --bundle static              # Default: prefer lib<name>.a, W0069 on .so fallback
#   --link name=path             # Ecosystem library (repeatable)
#   --hash sha256:<hex>          # Pin the preceding --link
#   --link-dir <path>            # Plain native linker search directory
#   --error-format human|short|json|json-rendered-ansi|sarif
#   --color auto|always|never
```

**Passing arguments to your program:**
```bash
owl run -- --my-arg value    # owl forwards everything after --
mire run ... -- --my-arg value
```

**Test runner:**
```bash
owl test                    # auto-generates config, runs tests/ dir
mire test tests/ --config bin/.cache/mire-test-config.toml --lib-dir ~/.owl/libs --lib-dir bin/debug/deps --runtime minimal
```

> **Tip:** `owl build --print-config` prints the normalized config Owl would pass to the compiler. Pipe it to a file and use `--config` with `mire`.

### Linking and bundling

```bash
# Ecosystem library by name, optionally pinned to a content hash
mire build src/main.mire -L kioto=~/.owl/libs/kioto -H sha256:ab12...
mire build src/main.mire --link sdl=~/.owl/libs/sdl --link-dir /usr/local/lib

# Static archives are the default
mire build src/main.mire --bundle static         # prefer .a, W0069 on .so fallback
mire build src/main.mire --bundle static-strict  # require .a, E0404 otherwise
mire build src/main.mire --bundle dynamic        # link the .so
```

`-L/--link` without `name=path` is the legacy linker-directory form. It still
works but emits `W0061`; migrate to `--link-dir <path>`.

## Library status()

Every official Mire library exposes `pub fn status: () :str` and
`pub fn version: () :str`:

```mire
load mire
load kioto
use dasu(mire::status())
use dasu(kioto::status())
```

The report answers with the version of the package and one entry point per
namespace, each with a one-line help:

```
Library: kioto
Version: 3.1.1
Entry points:
  kioto::strings::len          length of a string in bytes
  kioto::time::now::ms         milliseconds since the Unix epoch
  ...
```

## MOR Registry

The official registry is at `mire-lang/libs`. Multi-version support:
- `kioto@2.5.0`, `kioto@3.1.0`, `kioto@3.1.1` (default: 3.1.1)
- `mire@1.2.4`, `mire@2.1.4-beta`, `mire@2.1.5-beta` (default: 2.1.5-beta)
- `owl@1.6.12` (default: 1.6.12)
- `sdl@1.3.1`, `sdl@1.3.2` (default: 1.3.2), `sqlite@0.1.0`, `sqlite@0.1.1` (default: 0.1.1), `wasm@0.3.1`, `wasm@0.3.2` (default: 0.3.2), `ilogical@0.1.0`, `ilogical@0.1.1` (default: 0.1.1)

## Documentation checks

The documentation of the compiler lives in `docs/`, and the reference of the
language in `SYNTAX.md`. Two scripts keep it honest:

```bash
# Every ```mire block of SYNTAX.md and of docs/ is compiled on its own.
MIRE_LIB_DIR=<workspace> python3 scripts/check-doc-examples.py --jobs 2

# Every relative link and every anchor of the markdown files is resolved.
python3 scripts/check-doc-links.py
```

A block tagged ```` ```mire no-check ```` is pseudo-code and is skipped; a
block tagged ```` ```mire panic=unwind ```` is built with `--panic unwind`, for
the blocks that show a `catch`. Every other block has to compile on its own:
a block that carries a placeholder (`...`) is reported as the fragment it is.
The example checker prints the file, the line and the diagnostic of the
compiler when a block does not build.

## Version History

See [CHANGELOG.md](CHANGELOG.md) for the full release notes.

### v4.4.60 - 2026-12-21
**The recovered map kernel returns and the string runtime gets faster**
- **The benchmark suite covers 53 verified comparison kernels.** The recovered `map_i64_keys` kernel exercises 100,000 scalar i64 inserts and lookups in Mire, Rust and C, and `verify` passes across the whole suite (53 comparison kernels plus the `noop` startup baseline).
- **The managed allocator skips its lock until a thread is spawned.** The first thread raises `rt_runtime_mark_threaded()` before `pthread_create`; the alloc/free/ensure-managed paths are also flattened for tcc. `str_concat_chain` moves from 1484 ms / 613.8 MB RSS to 889 ms / 3.8 MB, `map_ops` from 204 ms to 138 ms (1.13× Rust / 1.18× C).
- **Integer formatting and parsing avoid buffers and divisions.** `rt_i64_to_string` writes digits directly into the managed block with a reciprocal `/100` path, and `rt_string_to_i64` parses with a precomputed cutoff; `numeric_format` moves from 283 ms to 124 ms (2.18× Rust / 0.45× C) and `i64_to_str_1M` from 136 ms to 64 ms.
- **The H2 gap is resolved.** The measured cost was the runtime allocation and conversion paths, not the kernels; the refreshed benchmark table and notes record the outcome. `binary_tree_traversal` aligns its node pool with the C and Rust legs (35 ms / 34.2 MB to 8 ms / 19.0 MB).

### v4.4.59 - 2026-12-21
**The compiler is checked, a value is owned where it is kept, and the benchmark suite grows**
- **The language is checked before it is lowered.** The parser knows the forms the language has now, the types of the program are known before the code is written, and the compiler checks the program and lowers it. The forms of the language have tests of their own, and the contracts of the runtime are checked on their own.
- **The build reports what it is doing.** The compilation prints the tree of the modules it follows, the time each step took and an estimate of the whole. `MIRE_BUILD_UI=never` (or `0`) turns it off, and the cache is the one of the caller: a build that was given `--cache-dir` opens that directory and not the one of the environment.
- **A value is owned where it is kept.** A struct field that holds an owned pointer was freed by the scope that owned the field and by the scope that owns the value, so the same allocation was given back twice: the field keeps the value alive until its owner lets go of it. A slot that holds a counted value — a string, an atomic — owns one reference of its own, and the owner owns the other.
- **The runtime does what its documentation says.** The text of a float reads back as the same float, the growth of a map leaves the map as it was when it fails, a managed string is known by its mark and not by the address of its bytes, a count that does not fit gives up instead of growing a block without an end, a write to the standard streams writes everything or says that it did not, the descriptor behind the standard input is the descriptor of the standard input, and the managed allocator is safe to share between threads.
- **The examples of the documentation are compiled.** Every ```` ```mire ```` block of `SYNTAX.md` and of `docs/**` is built on its own, and a block that does not build is reported with the file, the line and the diagnostic of the compiler.
- **The benchmark suite covers seven more workloads and 52 kernels verify.** `i64_to_str_1M`, `str_concat_chain`, `string_build_large`, `alloc_many_small`, `ffi_roundtrip`, `binary_tree_traversal` and `matrix_multiply_small` measure string round trips, concatenation chains, progressive builds, small allocations, FFI overhead, pointer chasing and cache locality, in Mire, Rust and C.
- **Hot map and string calls bypass the catalog wrapper.** `map.get.i64`, `map.set.i64` and `str.concat.literal.i64` are lowered to direct calls into the runtime; `map_ops` goes from 1.98× to 1.65× the Rust leg.

### v4.4.58 - 2026-12-09
**The documentation describes the language as it is**
- **A generic enum may be written with its type arguments.** `Opt.Some(42)` infers the type and `Opt[str].Some("mire")` writes it, and the arm of a `match` may leave the arguments out: the arm resolves against the type the scrutinee carries.
- **A generic aggregate may hold more than one type argument.** The fields of `struct Pair[A B]` are substituted independently, so each parameter becomes the concrete type of its own field.
- **A `maybe` is built and read the same way.** The tag of a `maybe` is a one-bit boolean and the methods compare against it, so `is::some()`, `is::none()`, `unwrap()` and `unwrap::or(default)` answer what they say. The `?` operator unwraps a `maybe` inside a function that returns one, and the empty value is accepted as `mu :maybe[i64]`.

### v4.4.57 - 2026-12-09
**The methods of a generic implementation are monomorphized**
- **A method of a generic implementation is instantiated per concrete type.** The same `impl` block serves `Box[i64]` and `Box[str]`, and the receiver keeps the concrete type of its own field.

### v4.4.56 - 2026-12-09
**The payloads of a generic type are monomorphized**
- **Every instantiation of a generic struct or enum has its own layout.** The payload is substituted with the arguments of the instantiation before the layout is built, and each instantiation gets its own constructor.

### v4.4.55 - 2026-12-09
**Closures are first-class values**
- **A closure can be stored, passed and called.** The type syntax `fn(param_types) :return_type` names a closure type; a value of that type is a function pointer together with the captured environment, so a parameter of that type can be called by its name.

### v4.4.54 - 2026-12-09
**A generic enum resolves in a pattern**
- **The variant of a generic enum is checked against the instantiation.** The pattern names `Opt[i64]` or `Opt[str]`, the payload is bound at the instantiated type, and each instantiation has its own tagged-struct layout.

### v4.4.53 - 2026-12-09
**The safe pipeline desugars to `try`**
- **The stage of a safe pipeline may fail.** The pipeline is written `value =>? stage`: the stage runs first and the pipeline unwraps what the stage handed back, and the failure is propagated instead of being unwrapped or panicking.

### v4.4.52 - 2026-12-09
**The patterns are evaluated**
- **A pattern may bind, compare and destructure.** An arm of a `match` runs only for the value it names: a literal is compared by its value, a string by its content, a range by its bounds, and the payload of a variant is bound by the arm that matches it.

### v4.4.51 - 2026-12-09
**The variant takes the double colon**
- **A variant of an enum is written `Enum::Variant` in a pattern.** The paths of the variants are joined with the double colon, next to the spelling of the namespace a name belongs to.

### v4.4.50 - 2026-12-09
**The arrow arm of `match` and the `@` wildcard**
- **An arm of a `match` may be written `pattern => value`.** The arrow form sits next to the block form, the case and the matched value may be written with parentheses, and the `@` wildcard is accepted alongside `_`.

### v4.4.49 - 2026-12-04
**The platform layer moves to the standard library**
- **The C platform layer is gone.** `src/pal/` is deleted, and with it the `pal_*` symbols in the runtime. The compiler keeps the runtime — the language's own services, named `rt_*` — and nothing else.
- **The platform layer is in the standard library.** It is written in Mire, in `mire/src/pal/`, one file per category: `load mire::pal::fs` and the calls are `fs::exists(path)`. It reaches the host through the C library.
- **The Python tooling is gone.** The extern inventory was a copy of a header that no longer exists; the standard library's own suite covers the layer now.
- **A static library builds.** The static path passed `--target` to `llc`, which is not one of llc's options, and the compiler reported a broken pipe instead of the option llc complained about.
- **The dependencies are pinned to the migrated releases.** The manifest names `kioto@3.1.1`, `mire@2.1.5-beta` and `sqlite@0.1.1`, and the installer takes the standard libraries from the branches that carry the platform-layer migration.

### v4.4.48 - 2026-11-30
**Extern declarations agree, environment bridge**
- **Conflicting `extern fn` declarations are reported.** The function table keeps one signature per symbol name, so two packages that declared the same C symbol with different Mire types silently overwrote each other and the second package was type-checked against a prototype it never wrote. The conflict now fails with `E0005` at the second declaration, naming the first one; identical redeclarations stay legal.
- **Environment bridge.** `rt_env_get` / `rt_env_cwd` expose the process environment under names of their own, so the stdlib no longer declares `pal_env_get` with a type that collides with the one Kioto declares for the same C symbol.

### v4.4.47 - 2026-11-30
**Ownership, diagnostics and the process PAL**
- **A value returned from an inner scope stays alive.** The escape bookkeeping only marked the innermost scope, so a local declared outside a loop or a branch and returned from inside it was released on the return path. The caller received a pointer to freed memory: a string came back with a hole in the middle and the compiler that received it as an argument panicked on a non-UTF-8 byte.
- **A cached build keeps the position of its error.** The stored line and column were written back to the error but not to the diagnostic, so every replayed error reported "no source location available" and the SARIF region came out empty.
- **Background processes.** `rt_proc_start_argv2`, `rt_proc_poll`, `rt_proc_take` and `rt_proc_cancel` run a child without blocking the caller; the reader thread owns the child, so the process slots stay with the thread that created them.
- **Waiting on input.** `rt_io_wait` waits for a stream with a timeout, which is what lets a language server read a request without spinning.

### v4.4.46 - 2026-11-29
**Runtime bootstrap**
- **Math leaves lower to LLVM arithmetic.** The simple math leaves (`rt_math_leaf_add`, `rt_math_leaf_sub`, `rt_math_leaf_mul`) now emit the LLVM arithmetic instruction directly at the call site instead of forwarding through the runtime leaf wrapper. Hot math loops stop paying a runtime call per operation; outputs are unchanged.

### v4.4.45 - 2026-11-25
**Linking, bundling and diagnostics**
- **`--bundle static|static-strict|dynamic`.** Static archives are preferred; `static` falls back to the shared object with `W0069`, `static-strict` fails with `E0404`, and CRT libraries are never forced to static.
- **`-H/--hash sha256:<hex>`.** Pins the content of the preceding `--link name=path`; mismatches are `E0403`.
- **`-L/--link` takes `name=path`.** The legacy directory form still works with `W0061`; `--link-dir` is the explicit native search path.
- **Diagnostic formats.** `--error-format human|short|json|json-rendered-ansi|sarif`, `--message-format human|json`, `--color auto|always|never`.
- **Hash map probing.** Bitmask bucket indexing over power-of-two capacities; `map_ops` 1.56× → 1.37× Rust and 1.63× → 1.43× C.

### v4.4.44 - 2026-11-12
**Runtime safety and installation**
- **String addition preserves live operands.** Code generation leaves ownership decisions to MIR drops instead of treating every LLVM `ptr` temporary as owned. This prevents double frees in complex Owl builds.
- **ARM installer defaults are verified.** Mire and Owl versions match their embedded release versions.

### v4.4.43 - 2026-11-12
**Runtime reliability and release validation**
- **Managed string reuse respects physical capacity.** Reused blocks are selected by actual capacity, preventing writes beyond a smaller block after allocator churn.
- **String vectors own stable copies.** Pushing a managed temporary no longer relies on the source expression remaining alive.
- **Installer and release checks validate embedded versions.** Mismatched archives fail clearly instead of claiming the requested release was installed.

### v4.4.42 - 2026-11-11
**Installer & CI**
- **Install/uninstall scripts rewritten.** Single-line progress output, fresh-vs-update detection, per-component flags (`--compiler`, `--owl`, `--kioto`, `--sdl`, `--sqlite`, `--wasm`), environment overrides, `aarch64` asset naming, `patchelf` fallback and MOR registry configuration. The uninstaller runs when piped to either `bash` or `sh`.
- **RHEL 10 support.** The dependency step skips `tcc` and `libsodium` when `dnf` cannot provide them and builds both from source instead of failing.
- **Release workflow builds the compiler only.** The `owl` job moved to the owl repository, which downloads the precompiled `mire` from the matching release.
- **Version alignment.** `mire --version` reports `4.4.42`, and the bundled `owl` reports `1.6.2`.

### v4.4.15 - 2026-11-06
**Compiler & Runtime Performance**
- **64-bit GEP indices.** Array/vector addresses no longer truncate the index to `i32` and re-extend it; `sort_introsort` 102 → 59 ms and `binary_search` 48 → 22 ms, and indices past 2^31 no longer wrap.
- **Hot vector operations moved into Mire.** `len`, `get`, `set`, `pop`, `with_capacity` and `binary::search` read the header directly and inline; `alloc_pressure` 150 → 98 ms, `binary_search` 48 → 22 ms, `vec_pop_drain` 55 → 49 ms. `push` stays a thin extern because codegen already expands it to an inline fast path.
- **Deterministic, cache-line-aligned layout.** Functions are emitted `align 32`, extern wrappers are sorted, and `llc` aligns non-fall-through blocks to 64 bytes. Identical source now produces identical code placement, removing 20 % swings from `vec_growth`.

### v4.4.14 - 2026-11-05
**Compiler & Runtime Performance**
- **Indexing auto-derefs collection references.** `v[i]` works for `&vec[T]`/`&mut vec[T]`, reads and writes.
- **Map indexing handles string keys and untyped `{}`.** `m[k] = v` stores the map pointer returned by the runtime and records the inferred key/value kinds, so kind-fixing insertions are kept and later reads use the same path.
- **Incremental cache key includes the compiler binary**, so rebuilding the compiler invalidates artifacts from the previous build.
- **Vector bounds checks are inline.** Reads and writes load the header length directly instead of calling `rt_list_len`/`rt_check_bounds_i64` per element.
- **`vec::sort` is Mire code compiled by LLVM.** The hot loop walks the buffer through a raw pointer; `sort_introsort` fell from 292 ms to 102 ms.
- **`rt_i64_to_string` writes digits directly** (no `snprintf`); `numeric_format` fell from 487 ms to 274 ms, now slightly faster than the C reference.
- **`str::index::from`** enables allocation-free resumable search; `string_scan` fell from 3677 ms to 17 ms.
- **`ptr`/string comparisons compare contents**, fixing the `Result::Generics` tests.
- **`mire::status()`** added to the library root.

**Installation & Tooling Fixes**
- **Fixed libsodium dependency issue**: Installation script now properly handles bundled `libsodium.so.23` by setting RPATH via `patchelf` or creating a wrapper script with `LD_LIBRARY_PATH`.
- **Added tcc auto-installation**: The installer now attempts to install `tcc` (required for C object compilation) via package manager on apt/pacman/dnf/zypper systems.
- **Created complete uninstaller** (`install/uninstall.sh`): Removes binaries, libraries, configuration, and PATH entries with options for `--force`, `--dry-run`, `--keep-libs`, `--keep-config`, `--keep-path`.

**Owl Project Template Changes**
- **Project directory renamed**: `code/` → `src/` (matches standard conventions)
- **Output directory hardcoded**: Binary output always goes to `bin/` (removed `[paths].output` from `owl.toml`)
- **New entry point config**: Added support for `[project].input` as alternative to `[project].entry` (input takes precedence)
- **CLI file override preserved**: `owl run src/main.mire` still works and overrides config

### v4.4.13 - 2026-10-25
**Library status() function**
- **status() added to mire, kioto, sdl, sqlite, wasm libraries.** Each library now exposes `pub fn status: () :str` returning a formatted report.
- **owl export / owl -e now verifies status().** The export command checks whether the library being exported defines a `status()` function.

**MOR registry (mire-lang/libs)**
- **kioto: 2.5.0 (stable) + 3.1.0 (latest, default)**
- **mire: 1.2.4 (stable) + 2.0.0-beta (latest, default)**
- **sdl, sqlite, wasm, avenys, owl: latest version only**

**CI/CD and installation**
- Install script always gets latest versions via `get_latest_tag`
- Install script uses `owl install` for libraries with MOR registry
- Install script configures MOR registry automatically

### v4.4.12 - 2026-10-24
**CI/CD fixes**
- Fixed missing archive.c from owl build config
- Install pal runtime directory in build-owl
- Add compiler dependencies for tcc-based C object compilation
- Fix tcc error parsing for crypto library auto-detection
- Install script default repositories changed to `mire-lang/` org

## License

GNU General Public License v3.0
