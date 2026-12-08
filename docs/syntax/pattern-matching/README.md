# Pattern Matching

## match Statement

The body of an arm is a block, and the arms are written one after the other:

```mire
match value {
    1 { dasu("one") }
    2 { dasu("two") }
    _ { dasu("other") }
}
```

- The statement form has no result
- The arms are tried in the order they are written
- The first arm whose pattern matches runs its block

## match Expression

The same arms, with a block that carries a value, make an expression:

```mire
set result = match value {
    1 { "one" }
    2 { "two" }
    _ { "other" }
} :str
```

- Every arm must produce the same type
- The type ascription after `}` is required when it cannot be inferred

## Patterns

### Literal Patterns

```mire
match x {
    0 { dasu("zero") }
    42 { dasu("answer") }
    "hello" { dasu("greeting") }
    true { dasu("yes") }
}
```

- Integers, floats, strings and booleans
- Exact value match

### Wildcard

```mire
match x {
    1 { dasu("one") }
    _ { dasu("everything else") }
}
```

- `_` matches any value
- No binding
- Conventionally placed last

### Enum Variant Patterns

```mire
enum Reading {
    Empty
    Level(number :i64)
}

match reading {
    Reading.Empty { dasu("empty") }
    Reading.Level(n) { dasu(str::from::i64(n)) }
}
```

- The enum and the variant are joined with a dot
- The payload of the variant is bound by the pattern
- A variant of a generic enum is not resolved by the pattern, so the arm of
  `enum Boxed[T]` does not find `Boxed.Full`

## Not Evaluated Yet

The parser and the type checker accept a few shapes that the compiler does not
evaluate yet. An arm with one of them is taken as if its pattern had matched,
so a program that relies on one of them does not do what it says:

| Shape | Example | What happens |
|-------|---------|--------------|
| Identifier pattern | `n { use(n) }` | The arm always runs and the name is not bound |
| Or-pattern | `1 \| 2 { ... }` | The arm always runs |
| Range pattern | `0..10 { ... }` | The arm always runs |
| Guard | `1 when x > 5 { ... }` | The arm always runs, the condition is ignored |

## Exhaustiveness

- The compiler does not check that every variant of an enum is handled
- A `_` arm covers everything the arms above it did not
- Integers and strings have an infinite domain, so they are never exhaustive
  without a `_` arm
