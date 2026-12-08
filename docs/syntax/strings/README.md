# Strings

## String Type

```mire
set s = "hello" :str
// Internally: fat pointer { ptr: *u8, len: usize }
// UTF-8 encoded, NUL-terminated for C interop
```

- Immutable by default
- Length-prefixed (not NUL-terminated for Mire operations)
- NUL-terminated for C FFI

## Native Module (`mire::str`)

```mire
load mire::str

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
str::index::from(s, "ell", 2)  // The position from an offset
str::index(s, "xyz")           // -1 (not found)

// Replacement
str::replace(s, "l", "L")      // "heLLo" (all)
str::replace::first(s, "l", "L") // "heLlo" (first only)

// Splitting/Joining
str::split(s, " ")             // vec[str]
str::join(parts, " ")          // str

// Substring
str::substr(s, 1, 3)           // "ell" (start, len)
str::substr(s, 1, -1)          // "ello" (to end)

// Repetition
str::repeat(s, 3)              // "hellohellohello"

// Padding
str::pad::left(s, 10, "-")     // "-----hello"
str::pad::right(s, 10, "-")    // "hello-----"

// Conversions
str::from::i64(42)             // "42"
str::from::f64(3.14)           // "3.14"
str::from::bool(true)          // "true"
str::to::i64("42")             // 42

// Length
str::len(s)                    // 5

// Low-level
str::concat(s1, s2)            // s1 + s2
str::copy(s)                   // Deep copy
str::is::empty(s)              // Whether it has no bytes
```

A package that needs more — the character at an index, the replacement of
every occurrence — carries them in `kioto::strings`.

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
s.join(" ")
s.substr(1, 3)
s.repeat(3)
s.pad::left(10, "-")
s.pad::right(10, "-")
s.len()
s + " world"           // str::concat(s, " world")
```

- Parser normalizes `s.method()` -> `str::method(s)`
- Nested namespaces: `s.starts::with("he")` -> `str::starts::with(s, "he")`
- Overloads resolved by receiver type

## Concatenation

```mire
set a = "hello"
set b = "world"
set c = a + " " + b      // "hello world"
set c = str::concat(a " " b)
```

- `+` operator for string concatenation
- Chained: `a + b + c` -> single `rt_string_concat_n` call
- Compile-time constant folding: `"a" + "b"` -> `"ab"`

## Interpolation (dasu)

```mire
set name = "Alice"
set age = 30

dasu("Hello {name}, you are {age}")  // Prints: Hello Alice, you are 30
```

- `dasu(msg)` prints with interpolation
- `{var}` syntax for variables
- `{expr}` not supported (use variable)

## Literals

```mire
"hello"              // Regular string
"line1\nline2"       // Escape sequences
"tab\there"          // \t, \n, \r, \\, \", \'
"unicode: \u{1F600}" // Unicode escape (hex codepoint)
r"raw\nstring"       // Raw string (no escapes)
r#"raw with "quotes"//  // Raw with custom delimiter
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
// To string
str::from::i64(42)     // "42"
str::from::f64(3.14)   // "3.14"
str::from::bool(true)  // "true"

// From string
str::to::i64("42")     // 42
```

## Length and Indexing

```mire
set s = "hello"

str::len(s)        // 5 (byte length = codepoint length for ASCII)
```

The length is the number of bytes. A string of Unicode carries more bytes
than codepoints, so a package that counts characters reads them one by one —
`kioto::strings::char::at` is the helper that does it.

## C FFI

```mire
// From C string
extern fn getenv: (name :*const i8) :*mut i8 lib "c"
set s = mire::pal::host::from::cstr(getenv("PATH"))
```

- Mire `str` is fat pointer, C expects `char*`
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

- Strings are immutable (new allocation on modification)
