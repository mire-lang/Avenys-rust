# Closures

## Syntax

```mire
// Single expression
set inc = (x :i64) => x + 1

// Several parameters
set add = (a :i64, b :i64) => a + b

// Block body (several statements)
set process = (x :i64) => {
    set y = x * 2
    return y + 1
}

// No parameters
set get_five = () => 5
```

- `=>` arrow syntax
- The parameters are written with their types, between parentheses
- The return type of a closure is named by the type it produces: `fn(i64) :i64`
- A block body holds several statements, and the value comes from `return`
- A closure is called with the ordinary call syntax: `inc(41)`

## Environment Capture

```mire
set multiplier = 10 :i64

set scale = (x :i64) => x * multiplier  // Captures 'multiplier'
```

- The free variables of the enclosing scope become part of the environment of
  the closure
- Without an explicit capture clause, every captured binding is captured **by
  value** (move)
- The environment of a capturing closure is always allocated on the heap

## Capture Modes

A closure names the bindings it takes in a `with` clause. The clause comes
after the parameters and before the arrow:

```mire
load mire::vec

set shared = 10 :i64

// A shared capture: the closure reads the original binding
set read = () with (&shared) => shared

// A mutable capture: the closure writes the original binding
set counter = 0 :i64 mut
set bump = (a :i64) with(&mut counter) => {
    set counter += a
    return counter
}

// An explicit move: the closure takes the value
set data = [1 2 3] :vec[i64]
set consume = () with (move data) => {
    return vec::len(data)
}
```

- `&name` shares the binding: the closure reads the value the enclosing scope
  holds
- `&mut name` lends the binding out: the closure writes the original instead
  of a copy of it
- `move name` takes the value: the enclosing scope cannot use the binding
  afterwards
- Without a `with` clause, every captured binding is moved, which is what the
  capture by value above does
- The clause comes after the parameter list and before `=>`, as in
  `(a :i64) with(&mut counter) => { ... }` or
  `() with (move data) => { ... }`
- The clause is contextual: `with` is not a reserved word, and a program may
  still call a function named `with`
- The environment that holds the captures is always allocated on the heap

```mire
set counter = 0 :i64 mut
set bump = () with (&mut counter) => {
    set counter += 1
}
bump()
bump()
return counter == 2
```

- A shared capture is a borrow of the enclosing binding: the binding cannot be
  written while the closure lives
- A mutable capture is a mutable borrow: the closure may write the original
  binding, and the enclosing scope cannot write it directly at the same time
- A move capture invalidates the binding in the enclosing scope

## Nesting

A closure may be written inside the body of another one:

```mire
set outer = (x :i64) => {
    set inner = (y :i64) => x + y
    return inner(10)
}
```

- The inner closure sees the parameters of the outer one
- The nesting may go as deep as the program needs

## Use

```mire
load mire::vec

set nums = [1 2 3 4 5] :vec[i64]

// The vector functions of the standard library take the values, so a
// transformation is a loop
set doubled = [] :vec[i64] mut
for n in nums {
    set doubled = vec::push::i64(doubled n * 2)
}

return vec::len(doubled) == 5
```

- A closure is a value: it can be stored in a variable and called
- The standard library does not take a closure as an argument, so the
  higher-order forms (`map`, `filter`, `fold`) are written as loops

## Closure Types

A closure type names the parameters and the return type with the `fn` keyword:

```mire
fn apply: (operation :fn(i64) :i64, value :i64) :i64 {
    return operation(value)
}

fn combine: (operation :fn(i64 i64) :i64, left :i64, right :i64) :i64 {
    return operation(left, right)
}
```

- The syntax is `fn(param_types) :return_type`
- Parameters are written with their types, separated by commas or by whitespace
- The type goes after the `:` of a parameter:
  `operation :fn(i64) :i64`
- A parameter of closure type receives a function pointer together with its
  captured environment, so it may capture and call
- A closure passed as an argument is materialized before the call: the callee
  receives the function pointer and the environment as a pair, the way its
  parameter expects

```mire
fn add: (a :i64, b :i64) :i64 {
    return a + b
}

fn apply: (operation :fn(i64) :i64, value :i64) :i64 {
    return operation(value)
}

pub fn main: () {
    set inc = (x :i64) => x + 1
    set operation = add
    return apply(inc 41) == 42 && operation(19 23) == 42
}
```

- A closure is called with the ordinary call syntax: `inc(41)`
- A closure is called through the parameter name inside a function that took it

## Function Names Are Values

A plain, non-generic function name is also a function value. Its declared
signature is carried by the value, so it can be stored, passed to another
function, and called like a closure. The final example above stores `add` in
`operation` and calls it through that binding.

- At the MIR level, a plain function reference is `FunctionRef { env: null }`:
  it points at the function and has no captured environment
- A closure literal has the same callable shape, but its environment contains
  the values it captured
- A generic function cannot be a value because it has no single signature
- An `extern fn` cannot be a value because an external function has no
  Mire environment to carry

## Limitations

1. **A local binding cannot carry an explicit closure type** - the type is
   written after the `:` of a parameter or after the parameter list of a
   return type. `set inc :fn(i64) :i64 = ...` is a syntax error, and
   `set inc = (...) :fn(i64) :i64` is rejected by the type checker. A local
   closure binding does not need an annotation: its type is inferred
2. **No recursive closures** - a closure cannot call itself
3. **The capture environment is always on the heap** - it is allocated even
   when the closure never leaves the function that built it
