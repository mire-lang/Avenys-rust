# Foreign Function Interface (FFI)

## Overview

Mire supports calling C functions from dynamic libraries and the standard C runtime.

## Declaration

```mire no-check
// Library declaration
extern lib "SDL2"
extern lib "mylib" "/usr/lib/libmylib.so"

// Function declaration
extern fn function_name: (params) :return_type lib "library"
```

- `extern lib "name"` - single token, links with `-lname`
- `extern lib "name" "/path/to/lib.so"` - two tokens. When the path exists, the
  linker is given the file itself and the directory that holds it. When it
  does not exist, the linker is given `-lname`
- `extern fn ... lib "library"` - declares external function
- The name of a library may carry a module prefix: `extern lib "pal.fs"` links
  with `-lfs`

## Type Mapping

| Mire Type | C Type | Notes |
|-----------|--------|-------|
| `i8` | `int8_t` | 8-bit signed |
| `i16` | `int16_t` | 16-bit signed |
| `i32` | `int32_t` | 32-bit signed |
| `i64` | `int64_t` / `long` | 64-bit signed |
| `i128` | `__int128` | 128-bit signed |
| `u8` | `uint8_t` | 8-bit unsigned |
| `u16` | `uint16_t` | 16-bit unsigned |
| `u32` | `uint32_t` | 32-bit unsigned |
| `u64` | `uint64_t` | 64-bit unsigned |
| `u128` | `unsigned __int128` | 128-bit unsigned |
| `f32` | `float` | IEEE 32-bit |
| `f64` | `double` | IEEE 64-bit |
| `bool` | `int` (0/1) | Boolean |
| `char` | `uint32_t` | UTF-32 codepoint |
| `str` | `char*` | NUL-terminated |
| `*mut i8` | `void*` / `char*` | Raw mutable pointer |
| `*const i8` | `const void*` | Raw const pointer |

## Examples

### libc

```mire
extern fn puts: (msg :*mut i8) :i32 lib "c"

pub fn main: () {
    puts("Hello from libc!")
}
```

### SDL2

```mire
module sdl2

extern lib "SDL2"

extern fn SDL_Init: (flags :i64) :i64 lib "SDL2"
extern fn SDL_Quit: () lib "SDL2"

pub fn init_video: () :bool {
    return SDL_Init(0x00000020) == 0
}

pub fn quit: () {
    SDL_Quit()
}
```

## Binding to the platform layer

The platform layer is Mire code in the standard library, so a program that
wants the filesystem does not declare externs of its own: it loads the
category.

```mire
// kioto/modules/fs/mod.mr
load mire::pal::root

pub fn remove: (name :&str) :bool {
    set root = mire::pal::root::open(".")
    if root == 0 { return false }
    set ok = mire::pal::root::remove(root name)
    mire::pal::root::close(root)
    return ok
}
```

- Load the category, not a pile of `extern fn` declarations
- Wrap the calls in functions with names the package wants
- Keep the platform layer's vocabulary; the package's vocabulary is its own

The canonical path is used here because the package has a module of its own
called `fs`: the short name of a category follows the order the modules were
loaded in, and the canonical path always names the category it spells. A
category is published once, under that path.

A program that declares its own `extern fn ... lib "c"` still has to allowlist
those symbols, and the symbols the platform layer reaches, when its manifest
says `mode = "strict"`.

## Structs by value

A struct whose fields are all numbers or raw pointers crosses the boundary by
value: the struct of C and the struct of Mire have the same shape, so the
compiler hands the fields over one by one instead of passing the address of the
object.

```mire no-check
struct Pair {
    first :i64
    second :i64
}

extern fn rt_ffi_pair_sum: (pair :Pair) :i64 lib "c"

pub fn main: () {
    set pair = Pair(40 2)
    return rt_ffi_pair_sum(pair) == 42
}
```

A struct that C answers with comes back by value as well: the value is copied
into a block of its own, and the program reads the fields out of it.

```mire
struct Division {
    quot :i64
    rem :i64
}

extern fn ldiv: (numer :i64, denom :i64) :Division lib "c"

pub fn main: () {
    set result = ldiv(17 5)
    return result.quot == 3 && result.rem == 2
}
```

A struct whose fields C has no shape for — a string, a vector, a `maybe` —
crosses as a pointer instead. It still reaches C; only the way it crosses
changes. The checker refuses the struct only when it is not a pointer at all.

The fields have to be numbers or raw pointers. A `char` and an `i128` are
numbers too, but their layout is not the one C has, so they are not allowed in
a struct that crosses by value.

## Callbacks

C can call back into the program. The callback is written as a function type
in the declaration of the function of C:

```mire
load mire::pal::mem

extern fn qsort: (base :ptr, count :i64, size :i64, compar :fn(ptr ptr) :i32) lib "c"

fn compare_i64: (left :ptr, right :ptr) :i32 {
    // ...
    return 0 :i32
}

pub fn main: () {
    set buffer = mire::pal::mem::alloc(24)
    qsort(buffer, 3, 8, compare_i64)
}
```

C holds a plain function pointer, and a function pointer carries no
environment. The compiler writes a trampoline with the signature C expects and
hands over its address; the trampoline calls the function of Mire behind it
with an empty environment, which is what a function of the program has.

A closure that captures nothing crosses the same way:

```mire
load mire::pal::mem

extern fn qsort: (base :ptr, count :i64, size :i64, compar :fn(ptr ptr) :i32) lib "c"

pub fn main: () {
    set buffer = mire::pal::mem::alloc(24)
    qsort(buffer, 3, 8, (left :ptr, right :ptr) => 0 :i32)
}
```

A closure that captures something cannot cross: the function pointer of C has
nowhere to keep what it captured, so the compiler refuses it. A callback held
in a variable is refused for the same reason — the variable could be a
closure, and the pointer of C cannot carry one.

The answer of a function of C cannot be a callback: C calls a callback, it
does not hand one back.

## How It Works

1. **Parser**: `extern fn` -> `Statement::ExternFunction` with `lib_name`
2. **MIR Lowering**: `ExternFunction` -> `MirExternFunction`
3. **Codegen**: `MirExternFunction` -> LLVM `declare`
4. **Linking**: `toolchain.rs` adds `-L/path -lname` for linker

A struct that crosses by value is reached through a wrapper: the wrapper is
what reads the fields of the struct and hands them over one by one. A callback
is reached through a trampoline, written per call site.

## Limitations

1. **Scalar types only** - exact-width C counterparts, plus the pointers
2. **A callback carries no environment** - it has to be a function of the
   program, or a closure that captures nothing
3. **A struct that crosses by value has the fields of numbers** - a struct
   with any other field crosses as a pointer

## C ABI vs Mire ABI

| Aspect | Mire ABI | C ABI (via FFI) |
|--------|----------|-----------------|
| Calling convention | Custom (env_ptr first) | Target C ABI |
| Symbol naming | `fn_` prefixed | The name of the extern |
| Type layout | Specified in ABI doc | C standard layout |
| Return convention | Registers/sret per ABI | Per C ABI |

**Key**: `extern fn ... lib "c"` uses **C ABI** at boundary. Mire ABI used internally.

## Exporting Mire Functions to C

A library built with `artifact = "shared"` exports its functions under their
Mire names:

```mire
// In library (artifact = "shared")
@[no_main]
module mylib

pub fn add: (a :i64, b :i64) :i64 {
    return a + b
}
```

The symbol is `fn_add`:

```bash
nm -D libmylib.so | grep fn_add
```

A Mire function takes the environment pointer as its first argument, so a C
caller passes `NULL` there:

```c
int64_t (*add_fn)(void *, int64_t, int64_t) = dlsym(handle, "fn_add");
add_fn(NULL, 20, 22);
```

There is no attribute that turns a Mire function into a C one: the
`#[export_c]`, `extern "C" { ... }` and `#[no_mangle]` spellings are not part
of the language.

## Attributes

| Attribute | Effect |
|-----------|--------|
| `@[no_main]` | The library has no entry point of its own |

## Safety

- FFI is **unsafe** by nature
- Mire cannot verify C signatures
- Wrong declarations -> undefined behavior
- Wrap in safe Mire functions (kioto pattern)
