# Strings

## String Type

```mire
set s = "hello" :str
// Internally: fat pointer { ptr: *u8, len: usize }
// UTF-8 encoded
```

- Immutable by default
- Length-prefixed
- UTF-8 encoded

## Native Module (`mire::str`)

```mire
load mire::str

set s = "hello"
set parts = str::split(s, " ")
set s1 = "a"
set s2 = "b"

// Case
str::upper(s)           // "HELLO"
str::lower(s)           // "hello"

// Trimming
str::trim(s)            // Remove leading/trailing whitespace
str::strip(s)           // Alias for trim

// Search
str::contains(s, "ell")        // true
str::starts::with(s, "he")     // true
str::ends::with(s, "lo")       // true
str::index(s, "ell")           // 1 (position)
str::index::from(s, "ell", 2)  // The first position at or after the offset
str::index(s, "xyz")           // -1 (not found)

// Replacement
str::replace(s, "l", "L")      // "heLLo" (all)
str::replace::first(s, "l", "L") // "heLlo" (first only)

// Splitting/Joining
str::split(s, " ")             // vec[str]
str::join(parts, " ")          // str

// Substring
str::substr(s, 1, 3)           // "ell" (start, len)

// Repetition
str::repeat(s, 3)              // "hellohellohello"

// Padding
str::pad::left(s, 10, "-")     // "-----hello"
str::pad::right(s, 10, "-")    // "hello-----"

// Conversions
str::from::i64(42)             // "42"
str::from::f64(3.5)            // "3.5"
str::from::bool(true)          // "true"
str::to::i64("42")             // 42

// Length
str::len(s)                    // 5

// Low-level
str::concat(s1, s2)            // s1 + s2
str::concat::literal::i64("n=", 42) // "n=42"
str::push::str(str::copy(s), "!")   // Appends to a string the caller owns
str::copy(s)                   // Deep copy
str::is::empty(s)              // Whether it has no bytes
```

- The functions take the string by reference (`&str`), so a call does not
  move the value
- `str::substr` is clamped: a negative start becomes `0`, a length that runs
  past the end is cut short, and a length of zero or less gives the empty
  string. `str::substr(s, 1, -1)` is `""`, not the rest of the string
- `str::index` returns `-1` when the text is not there
- `str::to::i64` returns `0` for anything that does not start with a number

A package that needs more — the byte at an index, the replacement of every
occurrence under another name — carries them in `kioto::strings`:

```mire
load kioto::strings

set s = "hello"

set n = strings::len(s)              // The length in bytes
set c = strings::char::at(s, 1)       // The byte at an index, 0 to 255
set r = strings::replace::all(s, "l", "L")
set p = strings::pad::left(s, 8, "-")
```

## Method Syntax (Sugar)

```mire
load mire::str

set s = "hello"

s.upper()              // str::upper(s)
s.lower()
s.trim()
s.strip()
s.contains("ell")
s.starts::with("he")
s.ends::with("lo")
s.index("ell")
s.replace("l", "L")
s.replace::first("l", "L")
s.split(" ")
s.substr(1, 3)
s.repeat(3)
s.pad::left(10, "-")
s.pad::right(10, "-")
s.len()
s + " world"           // str::concat(s, " world")
```

- The receiver of the call becomes the first argument of the function
- Nested namespaces work too: `s.starts::with("he")` is
  `str::starts::with(s, "he")`
- The sugar only applies when the first argument of the function is the type
  of the receiver. `str::join` takes a `vec[str]`, so there is no `s.join(...)`

## Concatenation

```mire
load mire::str

set a = "hello"
set b = "world"
set c = a + " " + b      // "hello world"
set d = str::concat(a b)
```

- `+` operator for string concatenation
- Chained: `a + b + c` lowers to a single `rt_string_concat_n` call
- Compile-time constant folding: `"a" + "b"` becomes `"ab"`

## Interpolation (dasu)

```mire
set name = "Alice"
set age = 30

dasu("Hello {name}, you are {age}")  // Prints: Hello Alice, you are 30
```

- `dasu(msg)` prints with interpolation
- `{var}` syntax for variables
- `{expr}` is not supported, so bind the value to a variable first

## Literals

```mire
set a = "hello"              // Regular string
set b = "line1\nline2"       // Escape sequences
set c = "tab\there"          // \t, \n, \r, \\, \", \'
set d = "unicode: \u{1F600}" // Unicode escape (hex codepoint)
set e = r"raw\nstring"       // Raw string (no escapes)
set f = r#"raw with "quotes""#  // Raw with custom delimiter
```

### Escape Sequences

| Sequence | Meaning |
|----------|---------|
| `\n` | Newline |
| `\r` | Carriage return |
| `\t` | Tab |
| `\\` | Backslash |
| `\"` | Double quote |
| `\'` | Single quote |
| `\u{XXXX}` | Unicode codepoint (hex) |

## Conversions

```mire
load mire::str

// To string
str::from::i64(42)     // "42"
str::from::f64(3.5)    // "3.5"
str::from::bool(true)  // "true"

// From string
str::to::i64("42")     // 42
```

## Length and Indexing

```mire
load mire::str

set s = "hello"

str::len(s)        // 5 (byte length = codepoint length for ASCII)
```

The length is the number of bytes. A string of Unicode carries more bytes
than codepoints, so a package that counts characters reads them one by one —
`kioto::strings::char::at` is the helper that does it.

## C FFI

```mire
load mire::pal::host

set p = host::cstr("hello")     // A str as a C pointer
set s = host::from::cstr(p)      // A C pointer as a str
```

- Mire `str` is a fat pointer, C expects `char*`
- The conversion helpers live in the platform layer of the standard library

## Performance

| Operation | Complexity |
|-----------|------------|
| `len()` | O(1) |
| `concat` / `+` | O(n) (new allocation) |
| `substr` | O(n) (new allocation) |
| `replace` | O(n) |
| `split` | O(n) |
| `upper/lower` | O(n) |

- Strings are immutable, so a modification builds a new value
