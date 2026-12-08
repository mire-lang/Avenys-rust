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

1. **The safe pipeline (`?=>`) does not reach the code generator** - the
   compiler lowers it to a representation the back end rejects, so a chain
   with `?=>` fails to build
2. **First argument only by default** - use `self` for the other positions
3. **No implicit tuple unpacking** - `=>` passes a single value
