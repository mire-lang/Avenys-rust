# Types

## Primitive Types (Fixed Width)

| Category | Types | The literal infers |
|----------|-------|--------------------|
| Signed integers | `i8`, `i16`, `i32`, `i64`, `i128` | `i64` |
| Unsigned integers | `u8`, `u16`, `u32`, `u64`, `u128` | `i64` |
| Floats (IEEE 754) | `f32`, `f64` | `f64` |
| Boolean | `bool` | `bool` |
| Character | `char` (UTF-32) | `char` |
| String | `str` | `str` |
| Unit | `mu` | `mu` |

The unit value is the literal `mu`. There is no `()` expression:
`set u = ()` is a syntax error.

## Type Ascription

```mire
set x = 42 :i64        // Explicit type
set y = 3.14 :f64      // Float requires explicit or inference
set z = true :bool
set c = 'A' :char
set s = "hello" :str
set u = mu :mu         // The unit value
```

- `:Type` after the value names the exact type
- It is required when the inference is ambiguous, or for a non-default width
- The ascription goes after the value, never before it

## Conversion Rules

## Integer Widening (Safe, Implicit)

```mire
set a = 100 :i16
set b = a :i32         // OK: i16 -> i32 (zero/sign extend)
set c = b :i64         // OK: i32 -> i64
```

## Integer Narrowing (Explicit Required)

```mire
set a = 1000 :i64
set b = a :i16         // OK: the explicit ascription asks for it
// set c = 300 :i8     // Error: the literal does not fit in i8
```

The literal is checked against the type of the ascription. `300 :i8` is
rejected with `integer literal '300' does not fit in 'i8' (valid range
-128..=127)`.

## Integer <-> Float (Explicit Required)

```mire
set i = 42 :i64
set f = i :f64         // OK: explicit i64 -> f64
// set i2 = f :i64     // Error: a float does not become an integer
```

A floating point value does not reach an integer type. The compiler reports
`implicit conversion from 'f64' to 'i64' loses precision; an explicit cast is
required`. The cast is written with `as`:

```mire
set f = 3.14 :f64
set i2 = f as i64       // OK: the explicit cast
```

## Explicit Casts (`as`)

`as` is the explicit cast. It is the only form that may lose information; a
plain type ascription still refuses a lossy conversion.

```mire
set positive = 3.9 as i64     // 3: the cast truncates toward zero
set negative = -3.9 as i64    // -3, not -4
set exact = 42 as f64         // 42.0
set narrow = 258 as i8        // 2: the value does not fit i8
set code = 'A' as i64         // 65: the code point
```

- A float becomes an integer by truncating **toward zero**: `3.9` is `3` and
  `-3.9` is `-3`
- An integer becomes a float exactly, until the value is too large for the
  float to hold it
- A cast between two integer widths truncates the value to the width of the
  target
- A cast binds to the operand, so `1 + 2.9 as i64` is `1 + 2` and not `3`:
  write `(1 + 2.9) as i64` for the other reading
- The cast is an expression: it may be used anywhere a value is expected

## Boolean

```mire
set b = true :bool
set i = (if b { 1 } else { 0 }) :i64
```

A boolean does not become an integer either. The type checker accepts the
ascription and the code generator rejects it, so the value is written with
the `if` expression.

## Composite Types

## Tuples

A tuple groups fixed values of possibly different types. Its type lists the
element types in order:

```mire
set pair = (1, "two") :(i64 str)
set first = pair.0
set second = pair.1
```

- `(T1 T2 ...)` is the type of a tuple, with the element types in order
- The elements are read with `.0`, `.1`, and so on
- A tuple is destructured with `set (a, b) = pair`, or in a `match` arm
- The length is part of the type: `(i64 i64)` and `(i64 i64 i64)` differ

## Boxes (`box[T]`)

A `box` is a pointer-sized value that owns a payload on the heap:

```mire
set b = 42 :box
set p = own::(7)
set n = *p
```

- `box` / `box[T]` is a **type**, not a function: `box(42)` is rejected
- `own::(x)` is the explicit allocation; the payload is read with `*p`
- An ascription to a box type is a boxing step as well: `x :box[T]` puts the
  value in a box, and the binding that held the value gives it up
- The box owns its payload and releases it when its scope ends
- A recursive type stores its recursive field behind a `box`, as in the
  `List` enum of [collections](../collections/README.md)

## Atomics (`atomic[T]`)

An `atomic[T]` is a cell shared across threads. It is created and read through
the PAL:

```mire
load mire::pal::thread

set cell = mire::pal::thread::atomic::new::i64(0)
mire::pal::thread::atomic::store::i64(cell 42)
set n = mire::pal::thread::atomic::load::i64(cell)
```

- `atomic[T]` is the type of the cell; the constructor and accessors carry the
  payload type, as in `atomic::new::i64`
- `store` and `load` are the write and the read; see
  [concurrency](../concurrency/README.md)

## Skill Objects (`dyn Skill`)

A value of type `dyn Skill` carries a value together with the skill it
implements, so the call dispatches on the value at run time:

```mire
pub skill Printable { fn render: (self) :str }

struct Point { x :i64 y :i64 }
impl Printable for Point { fn render: (self) :str { return "point" } }

pub fn main: () {
    set p = Point(1, 2)
    set item = own::(p) :dyn Printable
    dasu(item.render())
}
```

- `dyn Skill` boxes the value and remembers the implementation
- The coercion is explicit: `own::(p) :dyn Printable`; it is never implicit
- A call on a `dyn Skill` goes through its vtable; see
  [skills](../skills/README.md)

## Strings (`str`)

```mire
set s = "hello" :str
set joined = s + " world"
```

- UTF-8 encoded
- A new string is built with `+` or with the functions of `mire::str`

## Arrays (`arr[T N]`)

```mire
set arr = [1 2 3 4 5] :arr[i64 5]
set x = arr at 2       // Index access
```

- Fixed size, the length is part of the type

## Vectors (`vec[T]`)

```mire
load mire::vec

set v = [] :vec[i64] mut
set v = vec::push::i64(v 1)
set v = vec::push::i64(v 2)
```

- Dynamic, heap-allocated
- The functions that carry a value take the type of that value, so the call
  is `vec::push::i64`, not `vec::push`

## Maps (`map[K V]`)

```mire
load mire::map

set m = {} :map[str i64] mut
set m = map::set::i64(m "key" 42)
```

- Hash map, heap-allocated
- The binding has to be `mut`

## References

```mire
set x = 10 :i64 mut
set shared = &x         // &i64 (borrowed reference)
// set exclusive = &mut x  // Error: the shared borrow is still alive
```

- `&T` = shared borrow (read-only)
- `&mut T` = exclusive borrow (read-write)
- The borrow checker enforces that a shared borrow and a mutable borrow of the
  same value are not alive at the same time. The error is
  `MSS Error: Multiple mutable references not allowed`

### Raw Pointers (FFI)

A raw pointer is named in the parameter of an `extern` declaration:

```mire
extern fn puts: (msg :*const i8) :i32 lib "c"
extern fn read: (buffer :*mut i8, size :i64) :i64 lib "c"
```

- `*mut T` = a mutable raw pointer
- `*const T` = a constant raw pointer
- The null pointer is the value `0` cast to a pointer: `(0 :ptr)`
- Only for FFI interop, and with no safety guarantees

## The Unit Type

```mire
set u = mu :mu
```

The unit type has no value of its own. It is the type of a function that
returns nothing, and the empty `maybe` carries it as its tag.
