# Control Flow

## Conditionals

### if / else

```mire
set condition = true :bool

if condition {
    // then branch
} else {
    // else branch
}
```

- `else` **must be on same line** as closing brace: `} else {`
- Braces required (no brace-less single-statement form)

### if as Expression

```mire
set a = 10 :i64
set b = 20 :i64
set max = if a > b { a } else { b }
```

- `if`/`else` can be used as expression
- Both branches must produce same type
- Type of expression is common type of branches

## Loops

### while

```mire
load mire::str

set i = 0 :i64 mut
while i < 10 {
    dasu(str::from::i64(i))
    set i += 1
}
```

- Condition evaluated before each iteration
- Body executes while condition is true

### do / while

```mire
load mire::str

set i = 0 :i64 mut
do {
    dasu(str::from::i64(i))
    set i += 1
} while i < 10
```

- Body executes **at least once**
- Condition checked after each iteration

### for (Iteration)

```mire
load mire::str

// Over range
for i in range(0 10) {
    dasu(str::from::i64(i))
}

// Over vector
set values = [1 2 3] :vec[i64]
for item in values {
    dasu(str::from::i64(item))
}

// With index
for item, idx in values {
    dasu("index {idx}: {item}")
}
```

- `range(start end)` produces the sequence `[start, end)`
- `range(start end step)` produces a sequence with a custom step
- The built-in iterables are vectors, arrays, and ranges
- A type that implements the `Iterable` skill may also be iterated; see
  [Skills](../skills/README.md)
- The optional index variable starts at `0`: `for item, idx in collection`

### find

```mire
set collection = [1 2 3]
set seen = 0 :i64 mut

find item in collection {
    set seen += item
}

return seen == 6
```

- Iterates the collection and runs the body for every element
- The variable `item` is bound to the current element
- `return` inside the body leaves the enclosing function
- There is no `else` branch: `find item in collection { ... } else { ... }` is
  a syntax error

## Loop Control

```mire
set processed = 0 :i64 mut

for item in [1 2 3] {
    if item == 0 {
        break      // Exit loop immediately
    }
    if item == 2 {
        continue   // Skip to next iteration
    }
    set processed += item
}

return processed == 4
```

- `break` exits innermost loop
- `continue` skips to next iteration
- Work in `while`, `do/while`, `for`, `find`

## Match Expressions

An arm is written `pattern => value`. See
[Pattern Matching](../pattern-matching/README.md) for the available patterns:

```mire
set value = 2 :i64
set result = match (value) {
    1 => "one",
    2 => "two",
    _ => "other"
} :str
```

- Pattern matching on values
- A literal pattern compares by value, and `_` catches everything else
- The type of the whole expression is the type of every arm
- Parentheses around the value and around each case are optional but
  recommended
- The block form is also accepted:
  `match value { 1 { "one" } _ { "other" } }`

## Match Statements

```mire
set value = 2 :i64

match (value) {
    1 => dasu("one"),
    2 => dasu("two"),
    _ => dasu("other")
}
```

- Statement form (no return value)
- Each arm body is a single statement, or a brace block for several statements
- Used for side effects

## Break / Continue in Match

```mire
set processed = 0 :i64 mut

for item in [1 2 0 3] {
    match item {
        1 { continue }     // Next iteration
        2 { set processed += 2 }
        0 { break }        // Exit loop
        _ { set processed += 1 }
    }
}

return processed == 2
```

- `break`/`continue` allowed in match arms inside loops
- Affects innermost enclosing loop
