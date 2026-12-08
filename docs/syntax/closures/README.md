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

## Limitations

1. **A closure cannot be passed to a function** - the type syntax has no
   `fn(param_types) :return_type`, and a parameter of type `function` cannot
   be called
2. **No mutable captures** - the captured variables are moved, not borrowed
3. **No recursive closures** - a closure cannot call itself
4. **Capture by value only** - there is no `&` or `&mut` in a capture
5. **No async closures** - use `async::task::spawn` for async work
