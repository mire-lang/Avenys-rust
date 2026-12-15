# Enums

## Declaration

```mire
// Simple variants
pub enum Color {
    Red
    Green
    Blue
}

// Variants with payload
pub enum Reading {
    Empty
    Level(number :i64)
}

// Multiple payloads
pub enum Event {
    KeyPress(key :i64)
    MouseMove(x :i64, y :i64)
    Resize(width :i64, height :i64)
    Quit
}
```

- `pub enum` = exported
- Variants listed one per line
- Payload types in parentheses
- Generic parameters: `enum Name[T] { ... }`

## Construction

```mire
pub enum Color {
    Red
    Green
    Blue
}

pub enum Reading {
    Empty
    Level(number :i64)
}

pub enum Event {
    KeyPress(key :i64)
    MouseMove(x :i64, y :i64)
    Resize(width :i64, height :i64)
    Quit
}

pub fn main: () {
    // Simple variant
    set c = Color.Red

    // Payload variant
    set level = Reading.Level(42)
    set event = Event.MouseMove(10 20)

    // With type ascription
    set sized = Event.Resize(800 600) :Event
}
```

- `Enum.Variant` for a simple variant
- `Enum.Variant(payload)` for a variant with a payload
- The enum and the variant are joined with a dot, the way the pattern of a
  `match` names them
- The type ascription goes **after** the value: `value :Type`
- For a generic enum the same spelling carries the type arguments:
  `Opt[i64].Some(42)`, and a payload-less variant takes its instantiation
  explicitly: `Opt[i64].None`
- A type argument may be left out when the payload infers it; a payload-less
  variant has nothing to infer from, so it takes the explicit form

## Pattern Matching

An arm is written `pattern => body`:

```mire
load mire::str

enum Reading {
    Empty
    Level(number :i64)
}

enum Event {
    KeyPress(key :i64)
    MouseMove(x :i64, y :i64)
    Resize(width :i64, height :i64)
    Quit
}

pub fn main: () {
    set reading = Reading.Level(3)
    set event = Event.MouseMove(10, 20)

    match (reading) {
        Reading.Empty => dasu("nothing"),
        Reading.Level(n) => dasu(str::from::i64(n))
    }

    match (event) {
        Event.KeyPress(k) => dasu(str::from::i64(k)),
        Event.MouseMove(x, y) => dasu("move"),
        Event.Resize(w, h) => dasu("resize"),
        Event.Quit => return
    }
}
```

- `match` works as a statement and as an expression
- The payload of a variant is bound by the pattern: `Reading.Level(n)`
- Several payloads are bound in order: `Event.MouseMove(x, y)`
- A wildcard arm `_` catches everything that no other arm caught; `@` is an
  experimental alias for `_`
- Parentheses around the value and around each case are optional but
  recommended
- The block form (`Reading.Empty { ... }`) is also accepted indefinitely, and
  the arrow form (`Reading.Empty => ...`) may be mixed with it
- The enum and the variant may also be joined with a double colon in a
  pattern: `Reading::Level(n)`. The double colon is the recommended spelling
  for patterns, while the dot stays the spelling used for method calls
- For a generic enum, the arm names the variant of the instantiation:
  `Opt[i64].Some(value) => ...`. The type arguments may be written out or left
  out; an arm with them left out inherits the instantiation from the matched
  value

## Methods on Enums

An `impl` block gives an enum its own functions:

```mire
load mire::str

enum Reading {
    Empty
    Level(number :i64)
}

impl Reading {
    pub fn is::empty: (self) :bool {
        match self {
            Reading.Empty { return true }
            Reading.Level(n) { return false }
        }
        return false
    }

    pub fn value: (self) :i64 {
        match self {
            Reading.Empty { return 0 }
            Reading.Level(n) { return n }
        }
        return 0
    }
}

pub fn main: () {
    set r = Reading.Level(42)
    if !r.is::empty() {
        dasu(str::from::i64(r.value()))
    }
}
```

- The methods live in `impl Enum { ... }`
- `self` is the receiver, with the type of the enum
- A method can return the type of a payload
- The name of a method says the namespace it belongs to, and the segments are
  joined with `::`: `is::empty`, not `is_empty`

## Result and Option Helpers

A value that is either there or not is a `maybe`, and a value that is either a
success or a failure is a `result`. The standard library carries both as a
handle, and the modules `mire::maybe` and `mire::result` are the API over
them:

```mire
load mire::maybe
load mire::result
load mire::str

// Option
set m = maybe::some::i64(42)
if maybe::is::some(m) {
    dasu(str::from::i64(maybe::unwrap::i64(m)))
}
set fallback = maybe::unwrap::or::i64(m 0)
maybe::free(m)

// Result
set r = result::ok::i64(42)
if result::is::ok(r) {
    dasu(str::from::i64(result::unwrap::i64(r)))
}
result::free(r)
```

| Function | Returns | Description |
|----------|---------|-------------|
| `maybe::some::i64` / `::str` / `::f64` / `::ptr` | handle | A value that is there |
| `maybe::none` | handle | The absence of a value |
| `maybe::is::some` / `maybe::is::none` | `bool` | Whether the value is there |
| `maybe::unwrap::i64` / `::str` / `::f64` / `::ptr` | the value | The value, or a panic |
| `maybe::unwrap::or::i64` and its `str`, `f64` and `ptr` forms | the value | The value, or the fallback |
| `maybe::free` | — | Release the handle |
| `result::ok::i64` / `::str` / `::ptr` | handle | A success carrying a value |
| `result::err::i64` / `::str` / `::ptr` | handle | A failure carrying a value |
| `result::err::payload` | handle | The payload of a failure |
| `result::is::ok` / `result::is::err` | `bool` | What the handle carries |
| `result::unwrap::i64` / `::str` / `::f64` / `::ptr` | the value | The payload, or a panic |
| `result::unwrap::i64::or` and its `str`, `f64` and `ptr` forms | the value | The payload, or the fallback |
| `result::unwrap::err::str` | the value | The message of a failure |
| `result::free` | — | Release the handle |

The `?` operator unwraps a result and propagates the failure out of the
function — see [error handling](../error-handling/README.md).

## Visibility

```mire
pub enum PublicEnum {  // Exported
    Variant1
    Variant2
}

enum PrivateEnum {     // Module-internal
    First
    Second
}
```

- `pub enum` = exported
- No `pub` = module-private
- A variant has no visibility of its own: the enum is exported as a whole,
  and `pub Variant1` is a syntax error (`Expected identifier`)

## Layout

```
Enum representation:
- Discriminant: smallest integer fitting all variants (i8/i16/i32)
- Payload: union of all variant payloads
- Total size = discriminant + max payload size
- Alignment = max(payload alignments)
```

## Limitations

1. **No associated data on simple variants** - use payload variants
2. **No method overriding** - an enum does not extend another type, so its
   methods are not inherited; the methods of an enum live in its own `impl`
   block
3. **Recursive enums** - use a `box` field for self-referential payloads
