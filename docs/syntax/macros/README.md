# Macros

## Overview

Mire macros are **syntactic sugar over function calls** with special invocation syntax.

## Declaration

```mire
@[macro!]
pub fn assert: (cond :bool, msg :str) {
    if !cond {
        panic!("Assertion failed: {msg}")
    }
}

@[macro!]
pub fn dbg[T]: (value :T) :T {
    dasu("DEBUG: {value}")
    return value
}
```

- `@[macro!]` attribute on function
- Function must be `pub`
- Can be generic: `pub fn dbg[T]: (v :T) :T`
- A macro body calls another macro with the same `!`: `panic!(...)`

## Invocation

```mire
@[macro!]
pub fn assert: (cond :bool, msg :str) {
    if !cond {
        panic!("Assertion failed: {msg}")
    }
}

@[macro!]
pub fn dbg[T]: (value :T) :T {
    dasu("DEBUG: {value}")
    return value
}

pub fn main: () {
    set x = 5 :i64

    // Function-style (with parens)
    assert!(x > 0, "x must be positive")

    // The value of the macro is the value of the call
    dbg!(x)
}
```

- `name!(args)` syntax
- Arguments parsed as expressions
- A `!` invocation takes the same arguments as the function it names; there is
  no separate type-argument form, so an inferred generic is the way to use one

## The Manifest Registry

A macro is reachable because a manifest registers it. The standard library
registers `assert`, `dbg`, `panic`, `unreachable` and the check macros in the
manifest of its own package; a project registers its own macros the same way:

```toml
[macros]
ensure_answer = "tests/Macros/Custom/mod.mire"
```

- The key is the name the `!` invocation uses, and the value is the file that
  declares the macro
- A dependency brings its own `[macros]` section into the program, which is how
  `assert!` and the rest are available without writing anything
- Only a registered name can be invoked with `!`
- E0019: macro not registered
- E0020: macro not declared with `@[macro!]`

## Built-in Macros

| Macro | Description |
|-------|-------------|
| `assert!(cond, msg?)` | Panic if false |
| `dbg!(expr)` | Print debug, return value |
| `panic!(msg)` | Unconditional panic |
| `unreachable!(msg?)` | Mark unreachable code |

## How It Works

1. **Parser**: `name!(args)` -> `Expression::Macro`
2. **Type Check**: Validates macro exists, whitelisted, args match
3. **MIR Lowering**: Translates to `Call` to macro function
4. **Codegen**: Regular function call

## Design Properties

### Runtime Execution Only

- **No compile-time expansion** - macro runs at runtime
- **No AST manipulation** - no macro hygiene issues
- **No host code execution** - pure Mire

### Hygiene Guaranteed

- Macros are regular functions with lexical scope
- No token capture, no name collision
- Parameters are explicit

### Zero Compile-Time Cost

- No macro expansion phase
- No additional compilation passes
- Regular function call overhead only

## Registration Validation

```mire no-check
// E0019: Macro 'custom' is not registered in the manifest
custom!(42)

// E0020: Function 'foo' is not declared with @[macro!]
foo!(42)
```

- Compile-time validation through the manifest
- Strict mode enforces strictly

## Limitations

1. **No variadic arguments** - fixed arity
2. **No code generation** - cannot create new syntax
3. **No compile-time computation** - runtime only
4. **No attribute macros** - only function-like
5. **No derive macros** - use `@[derive(...)]` instead
