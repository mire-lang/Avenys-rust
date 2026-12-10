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
set result = add(5 3)      // Idiomatic: space-separated
set result = add(5, 3)     // Commas also accepted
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
struct Point { x :i64, y :i64 }

impl Point {
    pub fn dist: (self) :f64 {
        return sqrt((self.x * self.x + self.y * self.y) :f64)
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

## Static / Associated Functions

```mire
impl Point {
    pub fn new: (x :i64, y :i64) :Point {
        return Point(x, y)
    }
    
    pub fn origin: () :Point {
        return Point(0, 0)
    }
}

set p = Point::new(3, 4)
set o = Point::origin()
```

- No `self` parameter
- Called via `Type::name(...)`
- Used for constructors, factories

## Nested Functions

```mire
pub fn outer: (x :i64) :i64 {
    pub fn inner: (y :i64) :i64 {
        return x + y  // Captures x from outer scope
    }
    return inner(10)
}
```

- Functions can be defined inside other functions
- **Flattening pass** promotes to top-level as `outer::inner`
- Visibility (`pub`/`fn`) preserved
- Captured variables become implicit parameters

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
- A plain function name is **not** a first-class value: `set f = add` is
  accepted, but calling `f(2 3)` is rejected with `Unknown function 'f'`.
  Write a closure literal to hand a function to another function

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
