# Functions

## Declaration

```mire
// Public function
pub fn add: (a :i64, b :i64) :i64 {
    return a + b
}

// Private function (default)
fn helper: (x :i64) :i64 {
    return x * 2
}

// No return type (unit)
pub fn greet: () {
    dasu("Hello")
}
```

- `pub fn` = public (exported)
- `fn` = private (module-internal)
- Return type after `:`, `()` or omitted for unit
- Parameters: `name :type` separated by spaces (commas tolerated)

## Arguments

```mire
fn add: (a :i64, b :i64) :i64 { return a + b }

set sum_spaced = add(5 3)      // Idiomatic: space-separated
set sum_comma = add(5, 3)      // Commas also accepted
```

- Arguments separated by spaces (commas parsed but not required)
- No parentheses for zero-arg: `fn_name()` not `fn_name`
- There is no named-argument form: `greet(name: "Alice" age: 30)` is a syntax
  error. The values are passed in the order the parameters were declared

## Return

```mire
pub fn max: (a :i64, b :i64) :i64 {
    if a > b {
        return a
    }
    return b
}

// Implicit return (last expression)
pub fn add: (a :i64, b :i64) :i64 {
    a + b  // No return needed
}
```

- `return expr` for early exit
- Last expression in block is implicit return (if matches return type)
- Unit functions: `return` or implicit fall-through

## Methods (Instance Functions)

```mire
load mire::runtime::math

struct Point { x :i64, y :i64 }

impl Point {
    pub fn dist: (self) :f64 {
        return runtime::math::sqrt((self.x * self.x + self.y * self.y) :f64)
    }
    
    pub fn translate: (self dx :i64 dy :i64) {
        set self.x = self.x + dx
        set self.y = self.y + dy
    }
}
```

- Inside `impl Type { ... }`
- First parameter is `self` (owned), `&self`, or `&mut self`
- Called as `point.dist()`, `point.translate(1 2)`

### The Mutable Receiver

A method that writes to the object it is called on says so with `self mut`:

```mire
struct Counter { value :i64 }

impl Counter {
    pub fn bump: (self mut) :i64 {
        set self.value = self.value + 1
        return self.value
    }
}

pub fn main: () {
    set c = Counter(0)
    set n = c.bump()
}
```

- The receiver of a method is a pointer to the object, so `self mut` says
  what the method may do with it, not how it is passed
- The declaration of a skill says the same: a skill whose method writes to
  the receiver declares `fn next: (self mut) :maybe[Item]`, and an
  implementation that does not match it is rejected
- The marker is only allowed on the receiver, and only on the first
  parameter

## Static / Associated Functions

```mire
struct Point { x :i64, y :i64 }

impl Point {
    pub fn new: (x :i64, y :i64) :Point {
        return Point(x, y)
    }
    
    pub fn origin: () :Point {
        return Point(0, 0)
    }
}

pub fn main: () {
    set p = Point::new(3, 4)
    set o = Point::origin()
}
```

- No `self` parameter
- Called via `Type::name(...)`
- Used for constructors, factories

## Nested Functions

A function declaration inside the body of another function is not supported:
the inner name does not resolve, and a call to it is rejected with
`Unknown function 'inner'`:

```mire no-check
pub fn outer: (x :i64) :i64 {
    pub fn inner: (y :i64) :i64 {
        return x + y
    }
    return inner(10)
}
```

- A helper belongs next to the function that uses it, at the top level
- What a closure captures is a different matter, and that is supported; the
  limitation is the declaration itself
- A function of another module is reached through `load` and its namespace

## Closure Values (First-Class Functions)

A closure is a value: it can be stored in a variable, passed to a function and
called there. The type of a closure is written `fn(param_types) :return_type`:

```mire
// The type of a parameter
pub fn apply: (operation :fn(i64 i64) :i64, left :i64, right :i64) :i64 {
    return operation(left, right)
}

// A closure literal is a value of that type
set add = (a :i64, b :i64) => a + b
set result = apply(add, 2, 3)   // 5
```

- The type is `fn(param_types) :return_type`; the parameter types are
  separated by spaces or by commas
- The type goes after the `:` of a parameter: `operation :fn(i64 i64) :i64`
- A closure literal — `(a :i64, b :i64) => a + b` — is the value of that type
- The callee calls it with the ordinary call syntax: `operation(left, right)`
- A closure keeps the environment it captured, so the value that crosses the
  boundary is a function pointer together with that environment

### Function Names Are Values Too

A plain function name is a function value as well. It is a closure with an
empty environment: the signature comes from the declaration, so the value can
be stored, handed to another function and called like any other closure.

```mire
pub fn apply: (operation :fn(i64 i64) :i64, left :i64, right :i64) :i64 {
    return operation(left, right)
}

fn add: (a :i64, b :i64) :i64 {
    return a + b
}

pub fn main: () {
    set operation = add        // a function value
    dasu(operation(2 3))       // 5
    dasu(apply(add 2 3))       // 5 — handed to another function
}
```

- The value carries the declared signature, so a call through it is checked
  like any other call
- A generic function has no single signature yet, so it cannot be used as a
  value: `set f = identity` is rejected
- An `extern fn` has no environment pointer, so it cannot be used as a value
  either

## Generic Functions

```mire
pub fn identity[T]: (x :T) :T {
    return x
}

set a = identity[i64](42)      // Explicit instantiation
set b = identity("hello")      // Inferred: T = str
```

- `[T]` after name declares type parameter
- Explicit args: `fn[T](...)` or inferred from call
- Multiple params: `[T U]`
