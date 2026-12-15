# Libraries

> Library creation, dependencies, and Owl integration.

Version: **4.4.58**
Status: **Stable**
Date: **2026-12-09**

---

## Overview

Mire programs are organized as libraries via `owl.toml`. Owl is the package manager that resolves dependencies, builds projects, and manages the lifecycle of Mire libraries.

---

## Library Types

| Type | Output | Use Case |
|------|--------|----------|
| `bin` | Executable | Applications (default) |
| `static` | `.a` | Static linking, embedding |
| `shared` | `.so` / `.dylib` / `.dll` | Dynamic linking, plugins |

---

## Configuration

### In `owl.toml`

```toml
[build]
artifact = "shared"    # bin | static | shared
```

### Via CLI

```bash
mire build --artifact shared
mire build --artifact static
```

---

## Library Structure

Based on the design of **kioto** (stdlib) and **mire** (core lib):

```
my-lib/
├── owl.toml
├── code/
│   └── mod.mire          # Library root (entry = "code/mod.mire")
├── core/
│   ├── module_a/
│   │   ├── mod.mire      # Public API + extern declarations
│   │   ├── impl.mire     # Private implementation
│   │   └── types.mire    # Type definitions
│   └── module_b/
│       └── ...
└── tests/
    └── ...
```

### Key Principles

1. **`code/mod.mire` is the library root** - declares `@[no_main]`, loads submodules
2. **Submodules in `core/`** - each is a namespace (e.g., `strings`, `fs`, `math`)
3. **`extern fn` declarations** - at module root or in submodule `mod.mire`
4. **`[exports]` in `owl.toml`** - maps public names to module paths

---

## Library Root (`code/mod.mire`)

```mire no-check
@[no_main]
module mylib

// Load submodules
load mylib::strings
load mylib::fs
load mylib::math
```

The `@[no_main]` attribute tells the compiler that the library has no `main`
of its own, so no entry point is generated for it.

There is no `pub use`: re-exporting the symbols of another module is not part
of the language. `pub use mylib::strings::{len, upper}` is rejected with
`Expected fn, type, skill, struct, enum, or extern after visibility`. A
package exposes what it wants through the `[exports]` section of its
`owl.toml`.

---

## Submodule Pattern (`core/strings/mod.mire`)

```mire
module strings

// C runtime externs
extern fn rt_strings_len: (s :&str) :i64 lib "c"
extern fn rt_strings_to_upper: (s :&str) :str lib "c"

// Public API
pub fn len: (s :&str) :i64 { return rt_strings_len(s) }
pub fn upper: (s :&str) :str { return rt_strings_to_upper(s) }

// A nested namespace is a name with a `::` in it
pub fn starts::with: (s :&str, prefix :&str) :bool { return true }
```

- A function declaration inside the body of another function is not part of
  the language: a nested namespace is spelled with a `::` in the name of the
  function, and it is called as `strings::starts::with(...)`

---

## Exports Configuration (`owl.toml`)

```toml
[exports]
strings = "core/strings"
fs      = "core/fs"
math    = "core/math"
# Consumer does: load mylib::strings
```

Each intermediate directory needs its own `owl.toml` to expose submodules to deeper nesting.

---

## Dependencies (Owl)

Owl manages dependencies through `owl.toml [dependencies]`:

```toml
[dependencies]
kioto = { path = "~/.owl/libs/kioto", version = "3.1.1" }
mire = { path = "~/.owl/libs/mire" }
mylib = { path = "../my-lib" }
```

### Loading Dependencies

```mire no-check
// Package load (from [dependencies]) - direct calls
load kioto::strings
load mire::vec
load mylib::strings

// All calls are direct (no use! needed):
set x = strings::upper("hello")
```

### Local Load (`load!`)

`load!` loads a local file of the project:

```mire no-check
load! /utils/string    // From the root of the project
load! math             // From the directory of this file
```

The path is written with `/` between bare identifiers. A leading `/` resolves
it from the root of the project. The target may be a directory (`main.mire`,
`main.mr`, `mod.mire`, `mod.mr`) or a file (`<name>.mire`, `<name>.mr`).

**Must use `use!` to call**: `set r = use! math::suma(2 3)`

---

## Building

```bash
# Shared library (.so / .dylib / .dll)
owl build --artifact shared

# Static library (.a)
owl build --artifact static

# Or via mire directly
mire build code/mod.mire --artifact shared --release -O3
```

### Output

| Type | Linux | macOS | Windows |
|------|-------|-------|---------|
| `cdylib` | `libmylib.so` | `libmylib.dylib` | `mylib.dll` |
| `staticlib` | `libmylib.a` | `libmylib.a` | `mylib.lib` |

---

## Consuming Libraries

### In Another Mire Project

```toml
# owl.toml
[dependencies]
mylib = { path = "../my-lib" }
```

```mire no-check
load mylib::strings

pub fn main: () {
    set s = strings::upper("hello")
}
```

### From C / Other Languages

```c
void *handle = dlopen("./libmylib.so", RTLD_LAZY);
int64_t (*len_fn)(const char*) = dlsym(handle, "fn_strings.len");
len_fn("hello");
```

---

## Owl as Package Manager

Owl handles all project management:

| Command | Description |
|---------|-------------|
| `owl new <Name>` | Create new project |
| `owl build` | Build project |
| `owl run` | Build and run |
| `owl test` | Run tests |
| `owl check` | Validate dependencies, loads and ABI |
| `owl debug` | Compiler introspection (tokens, AST, IR) |
| `owl load <name>` | Add a dependency to `owl.toml` |
| `owl install [<name> [ver]]` | Resolve and install dependencies |
| `owl checkup` | Project diagnostics and repair |
| `owl deps --prune` | Remove the unused dependencies |
| `owl export` | Package and sign |
| `owl reg add <url>` | Add a package registry |
| `owl clean` | Remove the build artifacts |

---

## Symbol Naming

Mire functions compile to LLVM symbols with a `fn_` prefix:

- A function of the entry module: `show` becomes `fn_show`
- A function of a loaded module: `str::from::i64` becomes `fn_str.from.i64`
- A nested namespace: `str::starts::with` becomes `fn_str.starts.with`
- An extern gets a wrapper: `fn_rt_strings_len_wrapper`

The separator between the parts of a name is `.`, and every function takes an
environment pointer as its first argument.

```bash
nm -D libmylib.so | grep fn_str
```

---

## Related

- [Mire ABI v4](../abi/README.md)
- [Runtime Configuration](../rt/README.md)
- [CLI and Configuration](../compiler/README.md)
- [Avenys Documentation Index](../README.md)

---

## License

GNU General Public License v3.0
