# Pipeline Operators

## Standard Pipeline (=>)

```mire
pub fn add3: (x :i64) :i64 { return x + 3 }
pub fn mul2: (x :i64) :i64 { return x * 2 }

set result = 5
    => add3
    => mul2
    => str::from::i64
// result = "16"
```

- `=>` passes the value on the left as the **first argument** of the function
  on the right
- The stages run from left to right, the way a Unix pipe reads
- A stage is a function name, with or without its own arguments:
  `=> add3(1)` calls `add3(1)` and pipes the value into the first argument

## Safe Pipeline (=>?)

```mire
set m = maybe::some::i64(42)
set n = m =>? maybe::some::i64
```

- `=>?` is the safe pipeline: the stage may fail, and the failure is propagated
  instead of being unwrapped or panicking
- `value =>? stage` runs the stage and keeps the failure of the stage
- `=>?` requires the stage to run over a `maybe` or a `result` value

## The Try Operator (?)

```mire
set m = maybe::some::i64(42)
set n = m ? maybe::some::i64
```

- `?` is the try operator over a single expression
- Over a `maybe`, `?` keeps the failure value instead of unwrapping
- Over a `result`, `?` unwraps the success and propagates the failure

## Spelled-Form Warning (?=>)

The safe pipeline is canonically written `=>?`. Writing the same shape with the
try operator first, `?=>`, is parsed as a try over a pipeline and it keeps a
partially predictable behavior; the compiler reports a warning for it, and
programs should use the canonical `=>?` spelling instead.

## Self Marker (Position Control)

```mire
// The value goes to the first position
set a = "hello" => str::concat("world")  // concat("hello" "world")

// The self marker says where the value goes
set b = "hello" => str::concat(self "world")  // concat("hello" "world")
set c = "world" => str::concat("hello" self)  // concat("hello" "world")
```

- `self` marks the position the piped value takes
- Without a `self`, the value goes to the first position

## Practical Examples

```mire
// String processing pipeline
set cleaned = input
    => str::trim
    => str::lower
    => str::replace("  " " ")
    => str::split(" ")

// Numeric pipeline
set result = 100
    => math::sqrt
    => str::from::f64
```

## Precedence

Pipeline operators have **lowest precedence**:

```mire
set x = a + b => f  // Parsed as: (a + b) => f
```

- Use parentheses for clarity
- `=>` binds looser than all the other operators

## Limitations

1. **First argument only by default** - use `self` for the other positions
2. **No implicit tuple unpacking** - `=>` passes a single value
