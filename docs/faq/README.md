# Frequently Asked Questions

> Common questions about Avenys, Mire, and the toolchain.

Version: **4.4.58**
Status: **Stable**
Date: **2026-12-09**

---

## Getting Started

### How do I install Avenys?

```bash
# Build from source
cd /path/to/avenys
cargo build --release
cp target/release/mire ~/.cargo/bin/mire
```

### How do I create a new project?

```bash
owl new myproject
cd myproject
owl build
owl run
```

### What does `mire` do?

`mire` is the Avenys compiler. It compiles `.mr` and `.mire` source files to LLVM IR, then to native binaries. Commands: `build`, `run`, `test`, `check`, `debug`.

---

## Compilation

### Why does `mire build` fail with a linker error?

Check that all dependencies are in `--lib-dir` or `owl.toml [dependencies]`. Common causes:
- Missing `load` statements in source
- Stale `bin/.cache` - run `rm -rf bin/.cache`
- A standard library that does not publish the category the program loads

### What does "use of undefined value '@foo'" mean?

The compiler found a call to `@foo` that cannot be resolved. This happens when:
- The function is not declared with `extern fn`
- The module is not loaded with `load`
- A bare name is used instead of namespaced form (e.g., `fs::exists` not `fs_exists`)

Use `mire debug --ir` to inspect the generated IR.

### Why does `mire build` produce a very large binary?

Check `[build].runtime` in `owl.toml`. `runtime = "minimal"` links only the runtime units your program actually references. Use `runtime = "none"` to reduce size further. There is no `full` tier: it was removed after measurement showed it produced the same binary behavior at roughly 74% of the size, so `runtime = "full"` now resolves to `minimal`.

### How do I debug compilation errors?

```bash
mire debug src/main.mire --tokens  # Token stream
mire debug src/main.mire --ast     # AST
mire debug src/main.mire --ir      # LLVM IR
```

### What is the `--no-analysis-cache` flag for?

Disables the incremental compilation cache. Useful when:
- You suspect stale cached analysis
- Testing a clean rebuild
- Debugging compilation issues

---

## Language

### How do I print a value?

Use `dasu(value)` - there is no `println` in Mire.

### How do I define a struct?

```mire
struct Point { x :i64, y :i64 }
set p = Point(1 2)
```

- The fields are given in the order they were declared

### How do I define a function?

```mire
pub fn add: (a :i64, b :i64) :i64 { return a + b }
```

### How do I use external C functions?

```mire no-check
extern fn myfunc: (arg :i64) :i64 lib "c"
set result = myfunc(42)
```

- The name of an extern is the symbol of the C library, so it keeps the
  spelling of C
- The name of a function of Mire carries `::` between its parts, because it
  says which namespace it belongs to

### What are the differences between `i64`, `f64`, `str`, `bool`?

| Type | Size | Description |
|------|------|-------------|
| `i64` | 64-bit | Integer |
| `f64` | 64-bit | Floating point |
| `str` | managed | UTF-8 string |
| `bool` | i64 | true=1, false=0 |

### How do I handle errors?

A failure that a function can recover from is a `result`, and the standard
library carries it as a handle:

```mire
load mire::result
load mire::str

set r = result::ok::i64(42)
if result::is::ok(r) {
    dasu(str::from::i64(result::unwrap::i64(r)))
}
result::free(r)
```

The `?` operator unwraps a result and propagates the failure out of the
function. See [error handling](../syntax/error-handling/README.md).

### How do I write a `match` arm?

Both arm forms are supported and they may be mixed. The arrow form is the
convention shared with other languages:

```mire
set value = 2

match (value) {
    1 => "one",
    (2) => "two",
    _ => "other"
}
```

- The parentheses around the value and around a case are optional, and they
  are recommended
- `@` is an experimental alias for the `_` wildcard
- The enum and the variant of a pattern may also be joined with a double
  colon: `Reading::Level(n)`. The double colon is the recommended spelling
  for patterns, while the dot stays the spelling of a method call

See [pattern matching](../syntax/pattern-matching/README.md).

### How do I pass a function to another function?

A closure is a value, and its type is written `fn(param_types) :return_type`:

```mire
fn apply: (operation :fn(i64) :i64, value :i64) :i64 {
    return operation(value)
}

set increment = (value :i64) => value + 1
set result = apply(increment, 41)   // 42
```

- The type goes after the `:` of a parameter
- A plain function name is a function value too: `set f = add` compiles and
  `f(2 3)` calls it. The value is a closure with an empty environment, and it
  carries the signature the declaration wrote

See [closures](../syntax/closures/README.md).

### How do I write a generic enum?

The declaration carries the type parameters, and the construction writes them
next to the name:

```mire
pub enum Opt[T] {
    None
    Some(value :T)
}

set inferred = Opt.Some(42)       // Opt[i64]
set written = Opt[str].Some("mire")
```

- A payload-less variant needs the explicit form: `Opt[i64].None`
- A `match` arm with the type arguments left out inherits the instantiation
  from the matched value: `Opt.Some(value) => ...`

See [generics](../syntax/generics/README.md).

### What is the safe pipeline?

The safe pipeline is written `=>?`. The stage runs with the value as its
first argument, it has to hand back a `result` or a `maybe`, the pipeline
carries the payload of that outcome, and a failure is propagated out of the
enclosing function:

```mire
fn succeeding: (x :i64) :result[i64 str] {
    return ok(x + 1)
}

fn run: () :result[i64 str] {
    set v = 41 =>? succeeding   // v is 42
    return ok(v)
}
```

The spelled form `?=>` puts the try operator first. It still compiles and
still works, and the compiler reports it with the warning W0010.

See [pipeline](../syntax/pipeline/README.md).

---

## Runtime

### What is a "runtime tier"?

The runtime tier controls which `rt_*` functions are linked into your binary. Two
tiers: `minimal` and `none`.

`minimal` is demand-driven. The compiler scans the generated IR and keeps only the
runtime units the program references. A third tier, `full`, used to compile every
runtime source regardless of use. It was measured against `minimal` on the C2
allocation kernel and the panic diagnostic smoke — identical output, identical
diagnostics, roughly 74% of the binary size, and no measurable runtime
difference — and removed. A configuration that still says `runtime = "full"`
resolves to `minimal` rather than failing.

The platform layer is not part of any tier: it lives in the Mire standard
library, in Mire code, and the compiler has no platform sources to select.

### How do I use zero runtime?

```toml
[build]
runtime = "none"
nostartfiles = true
nostdlib = true
artifact = "bin"
```

A freestanding build links no Mire runtime and no C library. The
program provides what it uses: the runtime helpers, the C library functions
the compiler emits, the C library functions the platform layer calls, and the
`_start` entry point.
The compiler checks this before the link and names the symbols that are
missing. The result is a static ELF with no interpreter, no dynamic symbols
and no unresolved symbols.

See [Runtime tiers](../rt/README.md) for the full contract.

### Why does my freestanding build report missing symbols?

The `none` tier links neither the runtime nor the C library, so a program that
prints, allocates, or calls the platform layer has to implement those functions
in a `[c]` source. The compiler lists the symbols it could not find. The
standard macros a project declares are not a problem: the ones the program
does not call are dropped from the binary.

### Why is my program segfaulting?

Common causes:
- Accessing a moved value (use-after-move)
- Out-of-bounds array access
- NULL pointer dereference
- Use-after-free

Use `mire debug --ir` to inspect memory accesses in the IR.

---

## Tooling

### How do I use Owl?

Owl is the package manager for Mire projects:
- `owl new` - create project
- `owl build` - build
- `owl run` - build and run
- `owl test` - run tests
- `owl load` - load from registry
- `owl install` - install package
- `owl checkup` - check and repair
- `owl gc` - garbage collect unused packages

### How do I manage dependencies?

Add to `owl.toml [dependencies]`:
```toml
[dependencies]
kioto = { path = "~/.owl/libs/kioto", version = "3.1.1" }
```

Use `load kioto` to import. For nested modules: `load mire::vec`.

### How do I use the incremental cache?

The cache is automatic - it lives in `bin/.cache`. To disable: `mire build --no-analysis-cache`. To clear: `rm -rf bin/.cache`.

---

## Performance

### How do I optimize for size?

Use `runtime = "none"`, `nostartfiles = true`, `nostdlib = true`, and `-Oz`.
The binary then carries only the code the program reaches, and no C library
at all. The program has to provide its own entry point; see [How do I use
zero runtime?](#how-do-i-use-zero-runtime).

### How do I optimize for speed?

Use `-O3`, the default `minimal` runtime, and `artifact = "shared"` for shared library linking.

### How do I profile my Mire program?

```bash
mire build src/main.mire --release -O3
perf stat ./bin/release/main
```

---

## Known Limitations

### What is not yet supported?

- WASI Preview 2
- WASI file I/O, networking, processes
- Wasm threads
- Wasm GC/GC pointers
- Multiple memories
- Dynamic linking
- Trait objects / dynamic dispatch
- Multiple inheritance
- Private/protected access modifiers
- Operator overloading
- Async/await (native syntax)

---

## Related

- [Compiler CLI](../compiler/README.md)
- [Runtime Config](../rt/README.md)
- [The platform layer](../pal/README.md)
- [Avenys/Mire Docs Index](../README.md)

---

## License

GNU General Public License v3.0
