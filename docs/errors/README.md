# Error Code Reference

> All compiler error and warning codes with descriptions and fixes.

Version: **4.4.58**
Status: **Stable**
Date: **2026-12-09**

---

## Overview

Avenys uses a structured error code system. Each error has a unique code, a
descriptive message, and guidance on how to fix it.

The code of an error says which phase raised it:

| Range | Phase |
|-------|-------|
| E0001 | The lexer |
| E0003 | The parser |
| E0005, E01xx | The type checker |
| E0007 - E0013 | The borrow checker |
| E0014 | The backend |
| E0015 | The runtime |
| E0017 | The command line |
| E0403, E0404 | The linker |

---

## Error Codes (`E0xxx`)

### E0001 - Lexical Error

```
error[E0001] Lexical Error
  at source-file:line:col
  unexpected character
```

**Fix**: Check the character near the error location. Common causes: a missing
operator, misplaced punctuation, an invalid character.

---

### E0003 - Syntax Error

```
error[E0003] Syntax Error
  at source-file:line:col
  Expected '}' to close a block
```

**Fix**: Verify the braces are balanced. Ensure `} else {` is on the same
line. Check for a missing `fn`, `struct`, `enum`, `impl` or `module`
keyword.

---

### E0005 - Type Error

```
error[E0005] Type Error
  at source-file:line:col
  Unknown function 'f'
  = help: review the declared type and assigned expression
```

**Fix**: This is the default code of a type error. Add an explicit type
ascription (`:i64`) or make the expression produce the declared type. Check
the return types of the functions.

---

### E0007 - Ownership Error: Use After Move

```
error[E0007] Ownership Error
  at source-file:line:col
  MSS Error: Use after move - value was moved
```

**Fix**: Move the value explicitly with `move::(source) to destination`, or
borrow it with `&value` instead of taking it.

---

### E0008 - Ownership Error: Multiple Mutable References

```
error[E0008] Ownership Error
  at source-file:line:col
  MSS Error: Multiple mutable references not allowed
```

**Fix**: Only one `&mut` borrow of a value may be alive at a time. End the
first borrow before the second one starts.

---

### E0009 - Ownership Error: Mutation While Shared

```
error[E0009] Ownership Error
  at source-file:line:col
  MSS Error: mutation while a shared borrow is alive
```

**Fix**: A shared borrow (`&T`) is read-only. Mutate the value after the
shared borrow is over, or borrow it mutably (`&mut T`) instead.

---

### E0010 - Ownership Error: Move While Borrowed

```
error[E0010] Ownership Error
  at source-file:line:col
  MSS Error: move while borrowed
```

**Fix**: The value is borrowed, so it cannot be moved yet. End the borrow
first.

---

### E0011 - Ownership Error: Drop While Borrowed

```
error[E0011] Ownership Error
  at source-file:line:col
  MSS Error: drop while borrowed
```

**Fix**: The value is still borrowed when it goes out of scope. Keep it
alive until the borrows are over.

---

### E0013 - Ownership Error: Borrow Out Of Scope

```
error[E0013] Ownership Error
  at source-file:line:col
  MSS Error: borrow out of scope
```

**Fix**: A reference cannot outlive the value it points at. Move the owner
into the same scope as the reference.

The same code is used when the body of a thread may not run: a thread has a
stack of its own, so it may not keep a reference into the stack of the
function that started it, nor use a raw pointer.

```
error[E0013] Type Error
  at source-file:line:col
  thread::spawn: the body of a thread may not use a raw pointer. A thread runs
  on a stack of its own, so it may not keep a reference into the stack of the
  function that started it nor a raw pointer; share a value with a cell
  (`atomic[T]`) instead.
```

**Fix**: Share the value with a cell (`atomic[T]`) instead of a reference or a
raw pointer.

---

### E0014 - Backend Limitation

```
error[E0014] Backend Limitation
  at source-file:line:col
  the frontend accepted this program, but the backend cannot lower it yet
  = help: The frontend accepted this program, but the current Avenys backend
          cannot lower this construct yet.
```

**Fix**: Refactor the code to a construct the backend supports.

---

### E0015 - Runtime Error

```
error[E0015] Runtime Error
  at source-file:line:col
  runtime error occurred
```

**Fix**: The error was raised while the program ran. Check the input values,
the file paths and the resources the program needs.

---

### E0016 - Type Error: Unsafe Not Allowed

```
error[E0016] Type Error
  at source-file:line:col
  unsafe not allowed
  Function 'f' contains an unsafe block but @[deny(unsafe)] forbids it
```

**Fix**: Remove the `unsafe` block, or drop the `@[deny(unsafe)]` attribute
from the declaration.

---

### E0017 - CLI Error

```
error[E0017] CLI Error
  at Invalid command-line arguments
  Unknown option: --emit-ir
```

**Fix**: Run `mire --help` for the usage of the command.

---

### E0018 - Type Error: Alias On A Load

```
error[E0018] Type Error
  at source-file:line:col
  Sorry? Did you just use an alias on a `load` statement (`load mire as foo`)?
```

**Fix**: The alias syntax is not part of the language. A `load` exposes its
symbols under their own path.

---

### E0019 - Type Error: No Macro Named

```
error[E0019] Type Error
  at source-file:line:col
  no macro named 'panic'

  (macros are declared with `@[macro!]` and invoked with `name!(...)`)
```

**Fix**: Declare the macro with the `@[macro!]` attribute and list it in the
`[macros]` section of `owl.toml`.

---

### E0020 - Type Error: Forbidden Extern In A Macro

```
error[E0020] Type Error
  at source-file:line:col
  macro bodies cannot call extern function 'f' (not in [security].externs allowlist)
```

**Fix**: Add the extern to the `[security].externs` allowlist, or rewrite the
macro without it.

---

### E0021 - Type Error: Macro Not Allowlisted

```
error[E0021] Type Error
  at source-file:line:col
  macro 'f' is not allowed in this project's [security].macros allowlist
```

**Fix**: Add the macro name to the `[security].macros` allowlist of the
project.

---

### E0022 - Type Error: Extern Not Allowlisted

```
error[E0022] Type Error
  at source-file:line:col
  extern function 'f' is not allowed in [security].externs
```

**Fix**: Add the extern to the `[security].externs` allowlist of the project.

---

### E0023 - Type Error: Unsafe Block Not Allowed

```
error[E0023] Type Error
  at source-file:line:col
  unsafe blocks are not allowed in strict [security] mode
```

**Fix**: Remove the `unsafe` block, or relax the `[security]` settings of the
project.

---

### E0024 - Type Error: Asm Block Not Allowed

```
error[E0024] Type Error
  at source-file:line:col
  asm blocks are not allowed in strict [security] mode
```

**Fix**: Remove the `asm` block, or relax the `[security]` settings of the
project.

---

### E0100 - E0110 - Type Errors Of The Width Family

These errors come from the exact widths of the types. They carry the note
`Mire uses real types with exact widths. Use an explicit cast '(value :T)' to
convert.`

| Code | Name | Raised when |
|------|------|-------------|
| E0100 | `precision_loss` | A conversion loses precision, e.g. `f64` to `i64` |
| E0101 | `unsigned_precision_loss` | An unsigned conversion loses precision |
| E0102 | `float_precision_loss` | A floating point conversion loses precision |
| E0103 | `int_to_float_requires_cast` | An integer reaches a floating point type |
| E0104 | `float_to_int_requires_cast` | A floating point value reaches an integer type |
| E0105 | `sign_mismatch` | A signed value reaches an unsigned type, or the other way round |
| E0106 | `type_mismatch` | The types do not fit together |
| E0107 | `literal_out_of_range` | The literal does not fit the declared type |
| E0108 | `invalid_char` | The character is not valid for the type |
| E0109 | `str_bytes_mismatch` | The string does not carry the expected bytes |
| E0110 | `numeric_kind_mismatch` | The numeric kinds do not match |

**Fix**: Use an explicit type ascription for the conversion, and pick a type
the value fits in.

---

### E0403 - Link: Library Hash Mismatch

```
error[E0403] Native Dependency
  library `kioto` at `/home/user/.owl/libs/kioto`
  = help: the library does not match the `-H sha256:<hex>` you pinned
  = help: restore the pinned copy or update the hash deliberately
```

`-H/--hash` follows a `--link name=path` and pins that library's content. A
directory digest walks relative paths deterministically and skips `.git`,
`bin`, `target`, `.cache`, `logs` and `node_modules`.

**Fix**: Restore the pinned library, or update the hash if the change is
intended.

---

### E0404 - Link: Native Dependency Missing

```
error[E0404] Native Dependency
  no static archive for `sdl`
  = help: install the native dependency or package its static archive
  = help: `--bundle dynamic` links the shared object explicitly
```

`--bundle static-strict` requires `lib<name>.a`. `static` does not raise this
error: it falls back to the shared object with `W0069`.

**Fix**: Install or build the static archive, or choose `--bundle dynamic`.

---

## Warning Codes (`W0xxx`)

Warnings are off by default. Turn them on with `--show-warn`, and turn one
into an error with `-W <code>`.

| Code | Name | Raised when |
|------|------|-------------|
| W0001 | `unused_variable` | A variable is never used |
| W0002 | `unused_function` | A function is never called |
| W0004 | `implicit_type_annotation` | A variable relies on implicit typing |
| W0005 | `implicit_return_type` | A function has no declared return type |
| W0006 | `empty_function_body` | A function body is empty |
| W0007 | `multiplication_by_zero` | A multiplication by zero |
| W0008 | `division_by_zero` | A division by zero |
| W0009 | `modulo_by_zero` | A modulo by zero |
| W0010 | `deprecated_syntax` | A deprecated spelling is used |
| W0011 | `long_function` | A function is long |
| W0012 | `many_parameters` | A function has many parameters |
| W0013 | `empty_loop_body` | A loop body is empty |
| W0014 | `empty_if_branches` | An `if` has empty branches |
| W0017 | `unreachable_loop` | A loop cannot be reached, or cannot end |
| W0018 | `deep_loop_nesting` | The loops are nested too deeply |
| W0019 | `break_outside_loop` | A `break` or a `continue` outside a loop |
| W0021 | `negative_index` | An index may be negative |
| W0024 | `long_string_literal` | A string literal is very long |
| W0025 | `large_literal` | A list or a dict literal is very large |
| W0034 | `non_snake_case_variable` | A variable name is not snake_case |
| W0035 | `non_snake_case_function` | A function name is not snake_case |
| W0036 | `self_comparison` | An expression compares a value with itself |
| W0037 | `excessive_arguments` | A declaration or a call has too many arguments |
| W0038 | `duplicate_match_pattern` | A `match` repeats a literal pattern |
| W0039 | `variable_shadowing` | A binding shadows another one |
| W0040 | `missing_explicit_return` | A function does not end with an explicit `return` |
| W0041 | `uninitialized_variable` | A variable is declared without a value |
| W0042 | `infinite_while_true` | A `while true` loop has no `break` |
| W0043 | `deeply_nested_if` | The `if` statements are nested too deeply |
| W0044 | `unnecessary_mutable` | A `mut` binding is never reassigned |
| W0045 | `redundant_bool_compare` | A boolean is compared to `true` or `false` |
| W0046 | `simplifiable_if_return_bool` | An `if` returns `true` or `false` in both branches |
| W0047 | `string_concat_in_loop` | A string is concatenated inside a loop |
| W0048 | `unused_mutable_binding` | A mutable binding is never used |
| W0049 | `empty_match_body` | A `match` arm has an empty body |
| W0050 | `duplicate_namespace` | Two modules answer to the same short name |
| W0069 | `static_bundle_fallback` | Only the shared object of a library was found |
| W0070 | `panicking_public_api` | A public function can panic |

### W0010 - Deprecated Syntax

The safe pipeline is reported with this code when it is written `?=>`, the try
operator first. The canonical spelling is `=>?`:

```
warning[W0010] Deprecated Syntax
  at source-file:line:col
  '?=>' is the safe pipeline written with the try operator first; it keeps a partially predictable behavior
  = help: write 'value =>? stage' instead
```

The same code reports a call to a function marked with the
`@[deprecated("...")]` attribute.

---

### W0050 - Duplicate Namespace

```
warning[W0050] Duplicate Namespace
  at source-file:line:col
  ...
```

Two modules answer to the same short name. The first one loaded under that
name keeps it, and the other one stays reachable under its canonical path.
The warning becomes an error when the build denies it (`--deny W0050`).

---

### W0061 - Legacy `-L` / `--link` Form

```
warning[W0061 legacy_link_flag]: -L/--link without name=path is deprecated; use --link-dir <path>
```

A bare directory passed to `-L/--link` is still treated as a native linker
search path, but the form is deprecated. `--link` now names ecosystem
libraries as `name=path`.

**Fix**: Replace `-L <dir>` with `--link-dir <dir>`.

---

### W0069 - Static Bundle Fallback

```
warning[W0069 static_bundle_fallback]: no static archive for `sdl`; linking dynamically
  = note: `--bundle static` prefers `libsdl.a`; only `libsdl.so` was found
  = help: install the static archive, or request dynamic linking explicitly with `--bundle dynamic`
  = help: use `--bundle static-strict` to fail instead of falling back in CI
```

`--bundle static` is the default. When only the shared object exists it links
it rather than failing; `--bundle static-strict` turns this into `E0404`.

**Fix**: Install the static archive, or choose the bundle mode you actually
want.

---

### W0070 - Panicking Public API

```
warning[W0070::panicking_public_api] ── Panicking Public API
╭─[ source-file:line:col ]
│ ...
╰─ public function 'average' can panic: an integer division by zero
   ─┬─ help: return a `maybe` or a `result` instead, or tell the caller that the panic has to be recovered with `catch`
```

A public function is a promise to its callers. When the promise includes a
panic, the caller has to recover it with a `catch` — and a caller that does not
know cannot. The warning is raised on the declaration of the function, with
the place that can panic as a second label.

The lint reads the body, not the guard around it: a division under a check
that proves the divisor is not zero is still reported. A function that cannot
panic says so with the attribute `@[allow(panicking_public_api)]`.

The warning is raised for the public API of the program and of the packages it
loads, so the surface of the standard library is audited as well. A test, the
entry point (`main`) and a function whose name carries the panic in it
(`unwrap`, `panic`, `assert`) are not reported.

**Fix**: Return a `maybe` or a `result` instead of panicking, or mark the
function with `@[allow(panicking_public_api)]` when the panic cannot happen.

---

## Notes

- Warnings are **off by default** - enable them with `--show-warn`
- Warnings can be promoted to errors with `-W <code>`
- The error codes are stable within a release
- A runtime error reports the code the runtime raised

---

## Related

- [Compiler CLI](../compiler/README.md)
- [Avenys Documentation Index](../README.md)

---

## License

GNU General Public License v3.0
