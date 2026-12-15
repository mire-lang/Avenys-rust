# Pattern Matching

`match` accepts two arm forms. Both are supported indefinitely, and they may be
mixed in the same `match`.

## Arrow Arms

The arrow form follows the convention shared with other languages: the pattern
and the body are separated by `=>`.

```mire
set value = 2

match (value) {
    1 => dasu("one"),
    (2) => dasu("two"),
    _ => dasu("other")
}
```

- Arms are separated by commas; the comma after the last arm is optional
- Arms may also be written one per line without commas
- In the statement form the body is a single statement; in the expression form
  it is a single expression
- Use a brace block when the body needs several statements
- Parentheses around the matched value and around each case are optional
- Parentheses are recommended: they make the intent explicit and keep the
  parser unambiguous
- `@` is an experimental spelling of the wildcard, accepted next to `_`

## Block Arms

The original form writes the body of every arm as a brace block:

```mire
set value = 2

match value {
    1 { dasu("one") }
    2 { dasu("two") }
    _ { dasu("other") }
}
```

- The statement form has no result
- The arms are tried in the order they are written
- The first arm whose pattern matches runs its body

## match Expression

An arrow arm can also carry a value, which makes the whole `match` an
expression:

```mire
set value = 2

set result = match (value) {
    1 => "one",
    (2) => "two",
    _ => "other"
} :str
```

- Every arm must produce the same type
- The type ascription after `}` is required when it cannot be inferred
- The block form works as an expression too:
  `match value { 1 { "one" } _ { "other" } }`

## Patterns

### Literal Patterns

```mire
set x = 42

match x {
    0 { dasu("zero") }
    42 { dasu("answer") }
}

set text = "hello"

match text {
    "hello" { dasu("greeting") }
}

set flag = true

match flag {
    true { dasu("yes") }
}
```

- Integers, floats, strings and booleans
- Exact value match
- Every arm of one `match` compares against the same type, so the arms of a
  `match` on a number, a string and a boolean live in three different matches

### Wildcard

```mire
set x = 2

match (x) {
    1 => dasu("one"),
    _ => dasu("everything else")
}
```

- `_` matches any value
- No binding
- Conventionally placed last
- `@` is an experimental alias for `_`:
  `match (x) { 1 => dasu("one"), @ => dasu("everything else") }`

### Enum Variant Patterns

```mire
load mire::str

enum Reading {
    Empty
    Level(number :i64)
}

set reading = Reading.Level(3)

match (reading) {
    Reading.Empty => dasu("empty"),
    (Reading.Level(n)) => dasu(str::from::i64(n))
}
```

- The enum and the variant are joined with a dot
- The double colon (`Enum::Variant`) is accepted in patterns as well; the double
  colon is the recommended spelling for patterns, while the dot stays the
  spelling used for method calls
- The payload of the variant is bound by the pattern
- The arm runs only when the value holds the named variant
- For a generic enum, the arm names the variant of the instantiation:

```mire
load mire::str

enum Boxed[T] {
    Full(value :T)
    Empty
}

set sized = Boxed[i64].Full(42)

match (sized) {
    Boxed.Full(n) => dasu(str::from::i64(n)),
    Boxed.Empty => dasu("nothing")
}
```

- The type arguments may be written out or left out; a `match` arm with the
  type arguments left out inherits the instantiation from the matched value
- The dot form and the `::` form name the same arm; both carry the type
  arguments of the instantiation they are written with

### Binding Patterns

A bare name accepts every value and introduces the name in the body of the arm:

```mire
load mire::str

set value = 42

match (value) {
    bound => dasu(str::from::i64(bound))
}
```

- The name is bound to the matched value for the body of that arm
- The binding is a catch-all: an arm with a binding pattern is always taken
- A binding pattern makes the `match` exhaustive, so no `_` arm is needed
- The name is scoped to the arm and does not leak into the other arms

### Tuple Patterns

A parenthesised list of patterns matches a tuple of the same length, element by
element:

```mire
set pair = (1, "two")

match (pair) {
    (1, label) => dasu(label),
    (n, label) => dasu(label)
}
```

- The pattern must have as many elements as the tuple has fields
- Each element is itself a pattern: a literal, a binding, a nested tuple, and
  so on
- A tuple pattern with a binding element is a catch-all for its tuple type
- The same form destructures a tuple in a `set`:

```mire
set pair = (1, 2)
set (a, b) = pair
dasu("split")
```

- The names are bound to the tuple elements in order
- The tuple is consumed by the destructuring `set`

### Or-Patterns

`|` joins alternatives. The arm runs when either alternative matches:

```mire
set value = 3

match (value) {
    1 | 2 => dasu("small"),
    3 | 4 => dasu("medium"),
    _ => dasu("other")
}
```

- Alternatives are tried left to right
- Both alternatives must have the same type
- Strings compare by content, so `"a" | "b"` works as expected
- An or-pattern of literals is not exhaustive; add a `_` arm

### Range Patterns

`start..end` matches every value between its bounds, inclusive on both ends:

```mire
set value = 42

match (value) {
    1..10 => dasu("units"),
    11..100 => dasu("tens"),
    _ => dasu("hundreds")
}
```

- Both bounds are inclusive: `1..10` matches `1` and `10`
- The bounds must be numeric
- A range is not exhaustive; add a `_` arm

### Guards

`when` adds a condition to an arm. The arm runs only when the pattern matches
*and* the guard is true:

```mire
set value = 42

match (value) {
    bound when bound > 40 => dasu("large"),
    bound when bound > 10 => dasu("medium"),
    _ => dasu("small")
}
```

- The guard is a boolean expression
- The guard is checked after the pattern binds its names, so it may read them
- When the guard is false, matching continues with the next arm
- A guarded arm does not count towards exhaustiveness: the guard can still
  reject the value, so a `_` arm (or an unguarded arm) is needed

## Exhaustiveness

- A `match` on an enum must cover every variant, unless it has a `_` arm or a
  binding pattern
- A `_` arm covers everything the arms above it did not
- A binding pattern covers everything, so the arms after it are unreachable
- Integers and strings have an infinite domain, so they are never exhaustive
  without a `_` arm or a binding pattern
