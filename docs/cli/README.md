# CLI - Compiler Command-Line Interface

> Avenys compiler commands, flags, and usage.

Version: **4.4.60**
Status: **Stable**
Date: **2026-12-09**

---

## Overview

The Avenys compiler provides a unified CLI via `mire` binary. All commands share common flags and support a consistent configuration model.

---

## Commands

### `mire build`

Compile a Mire program to a binary or library.

```bash
# Basic usage
mire build src/main.mire

# Release build with optimization
mire build src/main.mire --release -O3

# With explicit paths
mire build src/main.mire \
  --lib-dir ~/.owl/libs \
  --output-dir bin/release \
  --cache-dir bin/.cache \
  --target x86_64-unknown-linux-gnu \
  --runtime minimal

# Shared library
mire build src/main.mire --artifact shared --release -O3

# Static library
mire build src/main.mire --artifact static --release

# Build with config file
mire build --config .mire-config.toml src/main.mire

# Disable incremental cache
mire build --no-analysis-cache src/main.mire

# Verbose (shows all intermediate steps)
mire build src/main.mire --verbose
```

### `mire run`

Build and run in a single command.

```bash
mire run src/main.mire                    # Debug
mire run src/main.mire --release          # Release
mire run src/main.mire -- --arg1 value1  # Pass args to the program
mire run src/main.mire -O3 --release      # With optimization
```

### `mire test`

Run tests defined in the project.

```bash
mire test                          # All tests
mire test tests/specific.mire      # Specific file
mire test --verbose                # Verbose output
mire test --no-run                 # Compile only, don't execute
mire test -j 8                     # Parallel execution
mire test --log                    # Record metrics
```

### `mire debug`

Emit intermediate representations for debugging.

```bash
mire debug src/main.mire --tokens  # Token stream
mire debug src/main.mire --ast     # Abstract syntax tree
mire debug src/main.mire --ir      # LLVM IR
mire debug src/main.mire --run     # Run with debug output
```

---

## Global Flags

| Flag | Description |
|------|-------------|
| `--lib-dir <path>` | Package directory (repeatable, colon-separated) |
| `-o, --output <file>` | Exact output filename |
| `--output-dir <dir>` | Output directory |
| `--cache-dir <dir>` | Incremental cache location |
| `--target <triple>` | LLVM target triple |
| `--cpu <name>` | LLVM CPU for instruction selection (native, x86-64-v3, ...) |
| `--runtime <tier>` | `minimal` or `none` |
| `--artifact <bin\|static\|shared>` | Output type |
| `--bundle <mode>` | `static` (default), `static-strict` or `dynamic` |
| `-L, --link <name=path>` | Ecosystem library, repeatable; the legacy `<dir>` form warns `W0061` |
| `--link-dir <path>` | Native linker search directory, repeatable |
| `-H, --hash <sha256:hex>` | Pin the content of the preceding `--link`; mismatch is `E0403` |
| `-l, --link-lib <name>` | Link a system library by name, repeatable |
| `--error-format <fmt>` | `human` (default), `short`, `json`, `json-rendered-ansi` or `sarif` |
| `--color <policy>` | `auto` (default), `always` or `never` |
| `--debug` | Use the debug build profile (the default) |
| `--release` | Release build |
| `-O, --opt-level <0-3\|s\|z>` | Optimization level |
| `--config <file>` | Config file (deprecated once the Owl protocol replaces it) |
| `--verbose` | Verbose output |
| `--help` | Show help |
| `--version` | Show version |

`--message-format human|json` and `--no-analysis-cache` are also accepted by
the compiler but omitted from its concise help output. The former selects the
diagnostic envelope; the latter disables analysis caching for a build.

### `mire test` flags

| Flag | Description |
|------|-------------|
| `--no-run` | Compile selected tests without executing them |
| `--jobs, -j <n>` | Set parallel test jobs; `0` uses logical CPU count |
| `--log` | Write test metrics under `tests/log/` |
| `--no-categorize` | Disable directory-based test grouping |
| `--show-warn`, `--sh-warn` | Show warning summary |
| `--position`, `--pos` | Show warning positions |
| `-r`, `--release` | Use release optimization for test binaries |
| `-d`, `--debug` | Use debug optimization for test binaries |

### Native C Compilation (repeatable)

| Flag | Description |
|------|-------------|
| `--c-source <path>` | C source file to compile and link |
| `--c-include <dir>` | C include search directory |
| `--cflag <flag>` | Raw flag passed to the C compiler |
| `--c-lib <name>` | Native library to link |
| `--define <name[=val]>` | Preprocessor define |

### Security (the `[security]` section, without a config file)

| Flag | Description |
|------|-------------|
| `--security-mode <m>` | open \| strict |
| `--extern <pattern>` | Allowed extern symbol, `*` suffix allowed |
| `--extern-lib <name>` | Allowed extern library |
| `--allow-macro <name>` | Allowed macro |
| `--allow-unsafe` | Permit unsafe blocks |
| `--macro <name=path>` | Bind a macro name to a source file |

### Warnings (for build/run/test)

| Flag | Description |
|------|-------------|
| `--show-warn` | Show warning summary |
| `--position` | Show per-file warning locations |
| `--no-warn <cat>` | Suppress warning category (repeatable) |
| `-W <code>` | Promote warning to error |
| `--deny <code>` | Deny specific warning code |

---

## Linking and Bundling

`-L/--link` names an ecosystem library and `-H/--hash` pins its content:

```bash
mire build src/main.mire -L kioto=~/.owl/libs/kioto -H sha256:ab12...
mire build src/main.mire --link sdl=~/.owl/libs/sdl --link-dir /usr/local/lib
```

A legacy `-L <dir>` (a bare directory, no `name=`) is still accepted as a
native linker search path, but emits `W0061`; use `--link-dir <path>` instead.
`-l/--link-lib` links a system library by name.

`--bundle` controls how ecosystem libraries are resolved:

| Mode | Behaviour |
|------|-----------|
| `static` (default) | Prefer `lib<name>.a`; if only the shared object exists, link it and report `W0069` |
| `static-strict` | Require `lib<name>.a`; a missing archive is `E0404`, never a fallback |
| `dynamic` | Link the shared object explicitly |

The CRT libraries (`c`, `m`, `pthread`, `dl`, `rt`, `gcc`, `gcc_s`, `stdc++`,
`util`) are always linked the platform way and are never forced to static.

## Diagnostics

`--error-format` selects how errors and warnings are rendered:

| Format | Use |
|--------|-----|
| `human` | Default; code, span, note and help |
| `short` | One line per diagnostic, `file:line:col: severity: message` |
| `json` | One JSON object per diagnostic, or an array when there are several |
| `json-rendered-ansi` | The same JSON plus a `rendered` field holding the coloured human text |
| `sarif` | SARIF 2.1.0 for GitHub code scanning and other CI viewers |

`--color auto|always|never` overrides terminal detection. The separate
`--message-format human|json` option is accepted by build/run/debug; it selects
the diagnostic message envelope independently of `--error-format`.

## Shell completion (Linux)

The repository includes Bash and Zsh completion helpers in `../../completions/`.
For Bash, source `/path/to/avenys/completions/mire.bash` from `~/.bashrc` and
`/path/to/avenys/install/completions/mire-up.bash` for the installer wrapper.
The Bash helpers use `COMP_WORDS` and `COMP_CWORD` directly and do not require
the `bash-completion` package.
For Zsh, copy `completions/mire.zsh` and
`install/completions/mire-up.zsh` to a directory on `fpath` as `_mire` and
`_mire-up`, then run
`autoload -Uz compinit && compinit`.

---

## Config Files

### `.mire-config.toml` (normalized compiler config)

Owl generates this file at `bin/.cache/mire-config.toml` for builds and `bin/.cache/mire-test-config.toml` for tests. It contains the full resolved configuration: project metadata, build settings, paths, and dependency library directories.

```toml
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
```

### `owl.toml` (project config for Owl)

```toml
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
sources = "src"
tests = "tests"
output = "bin"
cache = "bin/.cache"
generated = "bin/generated"

[cfg]
libs = "~/.owl/libs"
```

---

## Exit Codes

| Code | Meaning |
|------|---------|
| 0 | Success |
| 1 | Any failure: compilation, link, usage error or failing tests |
| 124 | Timeout, when the process is run under `timeout(1)` |

The compiler reports one non-zero status for every failure. Scripts that need
to distinguish kinds should read `--error-format json` or `sarif` rather than
the exit status.

> **Known issue (H1):** `owl test` currently exits `0` and prints no summary
> even when every test fails (e.g. `mire/` → `0/291`, `sqlite/` → `0/13`).
> This is a bug in Owl's test runner, not in the compiler: `mire test` invoked
> directly reports the correct counts and exit code. Do not gate CI on the exit
> code of `owl test` until H1 is fixed; use `mire test` directly or parse the
> verbose output instead.

---

## Examples

### Minimal Freestanding Program

```toml
# owl.toml
[build]
runtime = "none"
nostartfiles = true
nostdlib = true
```

```bash
mire build src/main.mire --release -O3
```

A freestanding build links no runtime and no C library, so the
program has to provide the entry point itself, in a `[c]` source:

```c
/* [c] source */
extern int main(int argc, char **argv);

void _start(void) {
    int code = main(0, 0);
    /* leave through the exit syscall of the target */
}
```

The result is a static ELF with no interpreter, no dynamic symbols and no
unresolved symbols. See [Runtime tiers](../rt/README.md) for what the program
has to provide besides the entry point.

### Library Build

```toml
# owl.toml
[build]
artifact = "shared"
```

```bash
mire build src/main.mire --release -O3 --artifact shared
```

Produces `libmain.so` (or `.dylib`/`.dll` on macOS/Windows).

### Cross-Compilation

```bash
mire build src/main.mire --target wasm32-wasip1 --release -O3
```

---

## Related

- [Compiler Internals](../compiler/README.md)
- [Configuration](../../README.md)
- [Avenys Documentation Index](../README.md)

---

## License

GNU General Public License v3.0
