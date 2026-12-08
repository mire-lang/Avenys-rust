# Error Handling

## The result type

A value that carries either a success or a failure has the type
`result[T E]`, and `E` defaults to `str`:

```mire
pub fn read_config: () :result[i64 str] {
    ...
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
pub fn add: (a :i64, b :i64) :result[i64 str] {
    set x = a + b?
    return ok(x)
}
```

## The result module

The standard library carries a result as a handle, and `mire::result` is the
API over it:

```mire
load mire::result

set r = result::ok::i64(42)
if result::is::ok(r) {
    dasu("the value is " + strings::from::i64(result::unwrap::i64(r)))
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

## The maybe module

The same shape for a value that is either there or not:

```mire
load mire::maybe

set m = maybe::some::i64(42)
if maybe::is::some(m) {
    dasu("the value is " + strings::from::i64(maybe::unwrap::i64(m)))
}
set fallback = maybe::unwrap::or::i64(m, 0)
maybe::free(m)
```

| Function | Returns | Description |
|----------|---------|-------------|
| `maybe::some::i64` / `::str` / `::f64` / `::ptr` | handle | A value that is there |
| `maybe::none` | handle | The absence of a value |
| `maybe::is::some` / `maybe::is::none` | `bool` | Whether the value is there |
| `maybe::unwrap::i64` / `::str` / `::f64` / `::ptr` | the value | The value, or a panic |
| `maybe::unwrap::or::i64` and its `str`, `f64` and `ptr` forms | the value | The value, or the fallback |
| `maybe::free` | — | Release the handle |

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

```mire
// Explicit panic
panic("Something went wrong")

// Assertion
assert(condition, "Message if false")

// Unreachable
unreachable("This code should never execute")
```

- `panic(msg)` calls `rt_panic_loc` with message
- `assert` only in debug builds (unless `--deny-warnings`)
- `unreachable` for compiler-known impossible paths

## Error Codes

Mire uses structured error codes:

| Code | Category | Description |
|------|----------|-------------|
| E0001 | Parse | Syntax error |
| E0002 | Type | Type mismatch |
| E0003 | Borrow | Use after move |
| E0004 | Borrow | Mutable + shared borrow |
| E0005 | Borrow | Not mutable |
| E0015 | Runtime | General runtime error |
| E0025 | Module | `use!` with `load` |
| E0026 | Module | `load!` without `use!` |
| W0001 | Warning | Unused variable |
| W0002 | Warning | Unused function |
| W0050 | Warning | Duplicate namespace |
| ... | ... | ... |

The full list of warning codes is in [the compiler reference](../../compiler/README.md#warning-codes-w0xxx).

## Best Practices

1. **Use `result` for recoverable errors** - file I/O, parsing, network
2. **Use `maybe` for optional values** - lookup, search, parsing
3. **Use `panic` for unrecoverable bugs** - violated invariants
