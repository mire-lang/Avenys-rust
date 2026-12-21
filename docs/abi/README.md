# Mire ABI v4

> Stable Application Binary Interface for the Mire programming language.

Version: **4.4.60**
Status: **Stable**
Date: **2026-12-09**

---

## Overview

The **Mire ABI v4** is the stable Application Binary Interface for the Mire programming language. It defines how validated Mire programs are represented in machine code.

### What is the Mire ABI

- **Memory layout** - size, alignment, padding, field offsets for all types
- **Calling convention** - argument passing, return values, register usage
- **Symbol naming and versioning** - mangling scheme, visibility, ELF versioning
- **FFI boundary** - C interoperability rules

### What is NOT the Mire ABI

The following are **language semantics**, not ABI concerns:

- Ownership metadata (no `S`/`R`/`M` suffixes in symbols)
- Lifetime encoding (no lifetime parameters in symbols)
- Borrow metadata (no borrow info in binary)
- Generic type representation (monomorphized internally)
- Async state machine layout
- Panic/unwind mechanics (v1 = abort)
- The platform layer (it is Mire code in the standard library)

---

## C ABI Compatibility

Mire provides **full C ABI compatibility** at the FFI boundary. When you declare:

```mire
extern fn printf: (fmt :*const i8, value :i64) :i32 lib "c"
```

- A variadic C function is declared with the arguments the program passes:
  the `...` spelling is not part of the language, so `printf` above is declared
  for one `i64` argument

The call uses the **target platform's C calling convention** (System V AMD64, AArch64, Windows x64). No Mire ABI conventions apply at this boundary.

### Key Points

- `extern fn ... lib "c"` emits LLVM `declare` with C calling convention
- Scalar types map to exact-width C counterparts (`i64` <-> `int64_t`, `f64` <-> `double`, `bool` <-> `int`)
- A `str` reaches C as the pointer to its bytes
- A struct whose fields are all numbers or raw pointers crosses the boundary
  by value, with the same shape on both sides
- A C function can call back into the program: the callback is written as a
  function type in the declaration, and the compiler writes a trampoline with
  the signature C expects. A callback carries no environment, so it has to be
  a function of the program or a closure that captures nothing

---

## Type Layout

### Primitive Types

| Type | Size | Alignment |
|------|------|-----------|
| `i8` / `u8` | 1 | 1 |
| `i16` / `u16` | 2 | 2 |
| `i32` / `u32` | 4 | 4 |
| `i64` / `u64` | 8 | 8 |
| `i128` / `u128` | 16 | 16 |
| `f32` | 4 | 4 |
| `f64` | 8 | 8 |
| `bool` | 1 | 1 |
| `char` | 4 | 4 |
| `ptr` / `*const T` / `*mut T` | 8 | 8 |

### Composite Types

- **Structs**: C-style field order, standard padding, trailing padding to alignment multiple
- **Enums**: Discriminant + payload union
- **A `maybe[T]`**: a one-bit tag and the payload, `{ i1, T }`
- **Arrays**: `[N x T]` - contiguous, no metadata
- **Str**: `{ ptr: *const u8, len: usize }` - fat pointer
- **Slices**: `{ ptr: *const T, len: usize }` - fat pointer
- **References**: `&T` = thin pointer for sized T, fat pointer for unsized

---

## Calling Convention (x86_64 System V)

### Argument Passing

```
fn_name(env_ptr, arg0, arg1, arg2, arg3, arg4, arg5, ...)
        RDI      RSI   RDX   RCX   R8    R9    stack...
```

- **Implicit `env_ptr`** (first arg): Always present, currently `null` for non-capturing functions
- **Registers**: RDI, RSI, RDX, RCX, R8, R9 (INTEGER class), XMM0-XMM7 (SSE class)
- **Stack**: Remaining arguments, 16-byte aligned
- **Aggregates > 16 bytes**: Passed via hidden sret pointer in RDI

### Return Convention

| Size | Convention |
|------|------------|
| <= 8 bytes | RAX |
| 9-16 bytes | RAX + RDX |
| > 16 bytes | Caller-allocated sret pointer in RDI, return in RAX |

---

## Symbol Naming

Every function is emitted with the `fn_` prefix, and the parts of a name are
separated by a `.`:

```
Function:  fn_<name>
Example:   fn_show

Module:    fn_<module>.<name>
Example:   fn_str.from.i64

Namespace: fn_<module>.<group>.<name>
Example:   fn_str.starts.with

Closure:   fn_closure_<n>
Example:   fn_closure_0

Extern:    fn_<extern>_wrapper
Example:   fn_rt_strings_len_wrapper
```

The name of the entry module carries no prefix: a function of the file that is
being compiled is `fn_show`, and a function of a module that was loaded is
`fn_str.show`.

The types do not appear in the name. A generic function is monomorphized, so
each instantiation is a function of its own with the name of the generic one.

**No lifetimes, no ownership markers, no borrowing metadata in symbols.**

---

## Symbol Versioning

- Uses **ELF symbol versioning** (`SHT_GNU_verdef` / `SHT_GNU_verneed`)
- **No `@v1` in mangling** - versioning is separate from mangling
- Compatible changes: new symbols, new optional parameters
- Breaking changes: removed symbols, changed signatures, struct layout changes

---

## FFI Layer (C Interoperability)

| Aspect | Mire ABI | C ABI (via FFI) |
|--------|----------|-----------------|
| Calling convention | Custom (implicit env_ptr) | Target C ABI |
| Symbol naming | `fn_` prefixed | The name of the extern |
| Type layout | Specified in this doc | C standard layout |
| Return convention | Registers/sret per this ABI | Per C ABI |

### The boundary

- An `extern fn` declaration names a C symbol. The declaration is the only
  place where the C ABI applies: the call uses the target platform's C
  calling convention and the name of the extern is the name of the symbol
- A Mire function that is called from C is a function of the library. It
  takes the environment pointer as its first argument, so a C caller has to
  pass `NULL` there
- A closure is a pair of a function pointer and an environment pointer. It
  is not a C function pointer, so it cannot be handed to a C function that
  expects one

---

## Runtime Tiers & ABI

| Tier | Runtime Symbols |
|------|-----------------|
| `minimal` (default) | Demand-driven (used only) |
| `none` | None (user provides) |

The legacy configuration value `full` aliases `minimal`; it does not select a
separate runtime or expand the linked ABI surface.

The platform layer has no ABI of its own: it is Mire code in the standard
library, and what it reaches is the C ABI of the C library.

---

## Object and Library Production

Mire IR is lowered to native objects by LLVM tooling. Static Mire libraries use `llc` for IR-to-object lowering and `llvm-ar` for archive creation. The runtime C sources remain a separate input: they are compiled as C objects and linked into the final library using their documented C ABI.

Shared-library linking uses `ld.lld` directly. Executable linking uses the Clang driver only as a target-aware CRT/libc/native-library link stage; Mire IR has already been lowered to an object by `llc`.

---

## ABI Conformance Rule

Documentation is not sufficient to establish ABI compatibility. A release is ABI-conformant only when the compiler's emitted symbols, layouts and calling conventions pass the ABI symbol and runtime conformance suites for the target. POO constructs (structs, impl methods, skills and associated methods) use the same Mire symbol and layout rules as ordinary functions; they do not introduce a second object model or a hidden runtime dependency.

---

## Verification

```bash
cargo test --release --test abi_consistency
# Expected: 126 symbols (128 compiler-emitted minus 2 struct-return)
```

---

## Related

- [Runtime Config](../rt/README.md)
- [The platform layer](../pal/README.md)
- [Avenys Doc Index](../README.md)

---

## License

GNU General Public License v3.0
