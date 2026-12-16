# Pipeline Operators

## Standard Pipeline (=>)

```mire
pub fn add3: (x :i64) :i64 { return x + 3 }
pub fn mul2: (x :i64) :i64 { return x * 2 }

set result = 5
    => add3
    => mul2
// result = 16
```

- `=>` passes the value on the left as the **first argument** of the function
  on the right
- The stages run from left to right, the way a Unix pipe reads
- The stage is the name of a function of the current module, and it takes one
  argument

## The Self Marker (Position Control)

```mire
load mire::str

// The marker says where the value goes
set b = "hello" => str::concat(self "world")  // concat("hello" "world")
set c = "world" => str::concat("hello" self)  // concat("hello" "world")
```

- `self` marks the position the piped value takes
- A stage that uses `self` is an ordinary call: the marker is replaced by the
  value and the call is made directly, so a function of a loaded module works
  as a stage this way
- Without a `self`, the value goes to the first position of the stage

## Safe Pipeline (=>?)

The safe pipeline is canonically written `=>?`. The stage runs with the value
as its first argument, it has to hand back a `result` or a `maybe`, the
pipeline carries the payload of that outcome, and a failure is propagated out
of the enclosing function:

```mire
load mire::result

fn succeeding: (x :i64) :result[i64 str] {
    return ok(x + 1)
}

fn failing: (x :i64) :result[i64 str] {
    return err("boom")
}

fn safe_value: () :result[i64 str] {
    set v = 41 =>? succeeding   // v is 42
    return ok(v)
}

fn safe_failure: () :result[i64 str] {
    set v = 41 =>? failing      // the failure leaves the function
    return ok(v)
}
```

- `value =>? stage` runs the stage and carries the payload of its outcome
- The stage has to return a `result` or a `maybe`; a stage that returns
  anything else is rejected with
  `Safe pipeline stage must return a result or a maybe, got ...`
- A failure of the stage is propagated out of the enclosing function, so the
  function has to return a `result` or a `maybe`

## The Try Operator (?)

```mire
load mire::result

pub fn unwrap_it: () :result[i64 str] {
    set value = ok(42)?
    return ok(value)
}
```

- `?` is the try operator over a single expression
- Over a `result`, `?` unwraps the success and propagates the failure
- It only works in a function that returns a `result` or a `maybe`; elsewhere
  it is rejected with
  `'?' operator can only be used in a function that returns result[T, E] or maybe[T]`

## Spelled-Form Warning (?=>)

The safe pipeline is canonically written `=>?`. Writing the same shape with
the try operator first, `?=>`, puts the try in front of the stage: it unwraps
the value before the stage runs, so the stage receives the payload and not the
container. The form still compiles and still works, and the compiler reports
it with the warning **W0010**:

```mire
load mire::result

fn succeeding: (x :i64) :result[i64 str] {
    return ok(x + 1)
}

fn spelled_form: () :result[i64 str] {
    set v = ok(42) ?=> succeeding   // v is ok(43)
    return v
}
```

- The value on the left of `?=>` has to be a `result` or a `maybe`, because
  the try operator unwraps it
- The warning says: write `value =>? stage` instead

## Precedence

Pipeline operators have **lowest precedence**:

```mire
fn f: (x :i64) :i64 { return x }

set a = 1
set b = 2
set x = a + b => f  // Parsed as: (a + b) => f
```

- Use parentheses for clarity
- `=>` binds looser than all the other operators

## Limitations

1. **The stage is a function of the current module** - a namespaced stage
   without a `self` marker is not resolved: `=> str::upper` is rejected with
   `Unknown identifier 'str'`. Write `=> str::upper(self)`
2. **A stage cannot carry its own arguments** - `=> add3(1)` is rejected by
   the optimizer
3. **First argument only by default** - use `self` for the other positions
4. **No implicit tuple unpacking** - `=>` passes a single value
