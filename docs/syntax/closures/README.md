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

- The variables of the enclosing scope are captured **by value** (move)
- The captured variables become part of the environment of the closure
- There is no explicit capture syntax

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
set nums = [1 2 3 4 5] :vec[i64] mut

// The vector functions of the standard library take the values, so a
// transformation is a loop
set doubled = [] :vec[i64] mut
for n in nums {
    set doubled = vec::push::i64(doubled (n * 2))
}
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
set inc = (x :i64) => x + 1
return apply(inc, 41) == 42
```

- A closure is called with the ordinary call syntax: `inc(41)`
- A closure is called through the parameter name inside a function that took it

## Limitations

1. **The closure type names a parameter, not a binding** - the type is
   written after the `:` of a parameter. A binding cannot carry it:
   `set inc :fn(i64) :i64 = ...` is a syntax error, and
   `set inc = (...) :fn(i64) :i64` is rejected by the type checker
2. **No mutable captures** - the captured variables are moved, not borrowed
3. **No recursive closures** - a closure cannot call itself
4. **No async closures** - use `async::task::spawn` for async work
5. **A plain function name is not a value** - `set f = add` compiles, but
   `f(2 3)` is rejected with `Unknown function 'f'`. Write a closure literal
   instead
