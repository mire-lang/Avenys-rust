# Control Flow

## Conditionals

### if / else

```mire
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
set max = if a > b { a } else { b }
```

- `if`/`else` can be used as expression
- Both branches must produce same type
- Type of expression is common type of branches

## Loops

### while

```mire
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
// Over range
for i in range(0 10) {
    dasu(str::from::i64(i))
}

// Over vector
for item in vec {
    dasu(str::from::i64(item))
}

// With index
for item, idx in vec {
    dasu("index {idx}: {item}")
}
```

- `range(start end)` produces sequence `[start, end)`
- `range(start end step)` with custom step
- Iterates over vectors, arrays, ranges
- Optional index variable: `for item, idx in collection`

### find

```mire
find item in collection {
    dasu(item)
}
```

- Iterates the collection and runs the body for every element
- The variable `item` is bound to the current element
- `return` inside the body leaves the enclosing function
- There is no `else` branch: `find item in collection { ... } else { ... }` is
  a syntax error

## Loop Control

```mire
while true {
    set x = ireru("Number: ")
    if x == "0" {
        break      // Exit loop immediately
    }
    if x == "" {
        continue   // Skip to next iteration
    }
    process(x)
}
```

- `break` exits innermost loop
- `continue` skips to next iteration
- Work in `while`, `do/while`, `for`, `find`

## Match Expressions

An arm is written `pattern => value`:

```mire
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
while true {
    match ireru("Number: ") {
        "0" { break }      // Exit loop
        "" { continue }    // Next iteration
        _ { process(1) }
    }
}
```

- `break`/`continue` allowed in match arms inside loops
- Affects innermost enclosing loop
