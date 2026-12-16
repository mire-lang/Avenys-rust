# Error Handling

## The result type

A value that carries either a success or a failure has the type
`result[T E]`, and `E` defaults to `str`:

```mire
pub fn read_config: () :result[i64 str] {
    return ok(42)
}
```

The constructors are `ok(value)` and `err(error)`:

```mire
set success = ok(42)
set failure = err("not found")
```

The `?` operator unwraps a result and propagates the failure out of the
function. It only works in a function that returns a result or a maybe:

```mire
load mire::result

pub fn unwrap_it: () :result[i64 str] {
    set value = ok(42)?
    return ok(value)
}
```

- `ok(value)` and `err(error)` build a result
- `?` unwraps a success and propagates a failure
- Outside a function that returns a `result` or a `maybe`, `?` is rejected
  with
  `'?' operator can only be used in a function that returns result[T, E] or maybe[T]`
- The safe pipeline `=>?` runs a stage that may fail and propagates its
  failure the same way — see [pipeline](../pipeline/README.md)

## The result module

The standard library carries a result as a handle, and `mire::result` is the
API over it:

```mire
load mire::result
load mire::str

set r = result::ok::i64(42)
if result::is::ok(r) {
    dasu("the value is " + str::from::i64(result::unwrap::i64(r)))
}
result::free(r)
```

| Function | Returns | Description |
|----------|---------|-------------|
| `result::ok::i64` / `::str` / `::ptr` | handle | A success carrying a value |
| `result::err::i64` / `::str` / `::ptr` | handle | A failure carrying a value |
| `result::err::payload` | handle | The payload of a failure |
| `result::is::ok` / `result::is::err` | `bool` | What the handle carries |
| `result::unwrap::i64` / `::str` / `::f64` / `::ptr` | the value | The payload, or a panic |
| `result::unwrap::i64::or` and its `str`, `f64` and `ptr` forms | the value | The payload, or the fallback |
| `result::unwrap::err::str` | the value | The message of a failure |
| `result::free` | — | Release the handle |

## The maybe type

A value that is either there or not has the type `maybe[T]`. The value is
unboxed: a one-bit tag and the payload.

```mire
// A value that carries a payload
set present = some(42) :maybe[i64]

// The empty value
set absent = mu :maybe[i64]
```

The methods read the value:

```mire
set present = some(42) :maybe[i64]
set absent = mu :maybe[i64]

set has_payload = present.is::some()
set has_no_payload = absent.is::none()
set payload = present.unwrap()          // 42
set fallback = absent.unwrap::or(0)     // 0
```

| Method | Returns | Description |
|--------|---------|-------------|
| `value.is::some()` | `bool` | Whether the value carries a payload |
| `value.is::none()` | `bool` | Whether the value is empty |
| `value.unwrap()` | `T` | The payload |
| `value.unwrap::or(default)` | `T` | The payload, or the fallback when it is empty |

The unit literal `mu` is the empty `maybe`: it has no payload to carry, so it
fits a `maybe[T]` whatever the payload type is.

The `?` operator unwraps a `maybe` the same way it unwraps a result. The
value it hands back is the payload, so a function that returns a `maybe`
wraps it again:

```mire
fn unwrapped: (value :maybe[i64]) :maybe[i64] {
    return some(value?)
}
```

## The maybe module

The standard library carries a maybe as a handle, and `mire::maybe` is the
API over it:

```mire
load mire::maybe
load mire::str

set m = maybe::some::i64(42)
if maybe::is::some(m) {
    dasu("the value is " + str::from::i64(maybe::unwrap::i64(m)))
}
set fallback = maybe::unwrap::or::i64(m, 0)
maybe::free(m)
```

| Function | Returns | Description |
|----------|---------|-------------|
| `maybe::some::i64` / `::str` / `::f64` / `::ptr` | handle | A value that is there |
| `maybe::none()` | handle | The absence of a value |
| `maybe::is::some` / `maybe::is::none` | `bool` | Whether the value is there |
| `maybe::unwrap::i64` / `::str` / `::f64` / `::ptr` | the value | The value, or a panic |
| `maybe::unwrap::or::i64` and its `str`, `f64` and `ptr` forms | the value | The value, or the fallback |
| `maybe::free` | — | Release the handle |

The handle and the `maybe[T]` value are two different things, and the
receiver's own type says which one a call means. The methods of the value are
`value.is::some()`, and the functions of the handle are
`maybe::is::some(handle)`.

## Custom Error Types

A failure carries whatever the program needs to carry:

```mire
enum MyError {
    NotFound(path :str)
    PermissionDenied
    InvalidFormat(msg :str)
}
```

An enum with an `impl` block carries its own helpers, the same way any other
enum does — see [enums](../enums/README.md#methods-on-enums).

## Panic

The panic primitives are macros of the standard library. They need no `load`
statement: they are scoped from the manifest of the project, so they are
available in a project that depends on the `mire` package.

```mire
set condition = false

// Explicit panic
panic!("Something went wrong")

// Assertion
assert!(condition, "Message if false")

// Unreachable
unreachable!("This code should never execute")
```

- `panic!(msg)` aborts the process with the message and the source location
- `assert!(cond msg)` aborts when the condition is false; it takes both
  arguments, and the one-argument form is rejected with
  `Function 'assert' expects 2 arguments, got 1`
- `unreachable!(msg)` aborts; it is the "this cannot happen" marker
- The macro is invoked with a `!`: `panic!(...)`, not `panic(...)`

## Recovering a panic

A build that unwinds lets a panic travel: the values the frames own are
released on the way out, and a `catch` may take the panic back.

```mire panic=unwind
load mire::maybe

pub fn main: () {
    set answer = catch {
        dasu("before the panic")
        10 / 0
    }
    if answer.is::some() {
        dasu("caught: " + answer.unwrap())
    }
}
```

The `catch` block is an expression of the type `maybe[str]`: `none` when the
body finished on its own, and `some(message)` when a panic was caught on the
way. The message is the one the panic carried.

The body is a block of the enclosing function, not a closure of its own: a
panic has to unwind through the frames that hold the values the body owns, and
the catcher has to come back to the frame that opened it. A `return`, a `break`
or a `continue` that leaves the body closes the catcher on the way out.

The build decides whether a panic can be caught at all. The default is
`panic = "abort"`: the process stops where the panic happened. A build that
unwinds says so:

```
mire run program.mire --panic unwind
```

or in the `[build]` section of the project:

```toml
[build]
panic = "unwind"
```

A build that aborts and a program that catches is a build error, not a
runtime surprise: the compiler says that the `catch` needs a build that
unwinds.

## A public API that can panic

A public function is a promise to its callers, and a panic in the promise is
one the caller has to recover. The compiler says so on the declaration of the
function (`W0070`, `panicking_public_api`):

```mire
pub fn average: (a :i64, b :i64) :i64 {
    return a / b     // the compiler warns: this public API can panic
}
```

The warning names the place that can panic: an integer division by zero, an
index outside the bounds of a collection, an `unwrap` of a `none` or of a
failed `result`, the first or the last element of an empty collection, or an
explicit panic. A function whose name carries the panic in it (`unwrap`,
`panic`, `assert`) is not reported, and neither is a test.

A function that cannot panic but looks like it can — because the guard is
around the division, and the compiler reads the body and not the guard around
it — says so with the attribute:

```mire
@[allow(panicking_public_api)]
pub fn gcd: (a :i64, b :i64) :i64 {
    if b == 0 { return a }
    return gcd(b a % b)
}
```

## Error Codes

Mire uses structured error codes:

| Code | Category | Description |
|------|----------|-------------|
| E0001 | Lexical Error | Unexpected character or token |
| E0003 | Syntax Error | The parser rejected the program |
| E0005 | Type Error | The types do not fit together |
| E0007 | Ownership Error | Use after move |
| E0008 | Ownership Error | More than one mutable reference |
| E0009 | Ownership Error | Mutat borrow is alive |
| E0010 | Ownership Error | Move while borrowed |
| E0011 | Ownership Error | Drop while borrowed |
| E0013 | Ownership Error | Borrow out of scope, or an unsafe violation |
| E0014 | Backend Limitation | The backend cannot lower the construct yet |
| E0015 | Runtime Error | The program failed while it ran |
| E0016 | Type Error | An `unsafe` block under `@[deny(unsafe)]` |
| E0017 | CLI Error | The command line was wrong |
| E0018 | Type Error | An alias on a `load` statement |
| E0019 | Type Error | No macro with that name |
| E0020 | Type Error | A macro body calls a forbidden extern |
| E0021 | Type Error | A macro is not in the `[security].macros` allowlist |
| E0022 | Type Error | An extern is not in the `[security]` allowlist |
| E0023 | Type Error | An `unsafe` block is not allowed |
| E0024 | Type Error | An `asm` block is not allowed |
| E0100-E0110 | Type Error | Width and cast errors |
| E0403 | Native Dependency | The library does not match the pinned hash |
| E0404 | Native Dependency | The native dependency is missing |
| W0010 | Warning | Deprecated syntax (`?=>`) |
| W0034 | Warning | A deprecated function was called |
| W0050 | Warning | Duplicate namespace |
| W0070 | Warning | A public function can panic |

The full list of error and warning codes is in [the error reference](../../errors/README.md).

## Best Practices

1. **Use `result` for recoverable errors** - file I/O, parsing, network
2. **Use `maybe` for optional values** - lookup, search, parsing
3. **Use `panic` for unrecoverable bugs** - violated invariants
