# Variables

## Declaration vs Reassignment

The `set` keyword handles both declaration and reassignment:

```mire
// Declaration (new binding)
set name = "Mire" mut

// Reassignment (the binding already exists)
set name = "Avenys"
```

- The first `set` of a name declares the binding
- A later `set` of the same name assigns to the binding that is already
  there, and it needs that binding to be `mut`
- A binding that is not `mut` is rejected with
  `Variable 'name' is not mutable, maybe you meant to use 'mut'`

## Immutability by Default

```mire
set name = "Mire"        // Immutable binding
// set name = "Other"     // Error: the binding is not mutable
```

- Every binding is immutable unless it is marked `mut`

## Constants

```mire
set PI = 3.14159 :f64 const
// set PI = 2.71        // Error: Cannot reassign constant 'PI'
```

- The `const` modifier makes the binding a constant
- A constant cannot be assigned again, and the error is
  `Cannot reassign constant 'PI'`

## Explicit Mutability

```mire
set counter = 0 :i64 mut

pub fn increment: () {
    set counter = counter + 1  // OK: the binding is mutable
}
```

- The `mut` modifier is what allows the reassignment
- The type ascription (`:i64`) is optional: `set counter = 0 mut` works the
  same way

## Compound Assignment

```mire
set x = 10 :i64 mut
set x += 5    // x = 15
set x -= 3    // x = 12
```

- Operators: `+=`, `-=`
- Only available on mutable bindings
- Equivalent to `set x = x + 5` but more concise

## Scope Rules

A block does not open a new scope. A binding declared inside one is still
there after it, and a `set` of a name that already exists reaches the binding
that is already there:

```mire
pub fn outer: () {
    set x = 1 :i64 mut

    if true {
        set x = 2      // Reassigns x, because x is mutable
    }
    // x is now 2

    if true {
        set y = 3 :i64 // A new binding
    }
    // y is still reachable here
}
```

- A `set` looks for a binding of that name and assigns to it
- A name that is not bound yet becomes a new binding
- A binding of an outer function is not visible from another function
- A function declaration inside the body of another function is not
  supported: the inner name does not resolve
