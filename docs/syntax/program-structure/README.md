# Program Structure

## Entry Point

An executable needs a `main` function:

```mire
pub fn main: () {
    // Program code here
}
```

- The function has to be named `main` and take no parameters
- `pub` is not required: `fn main: ()` is the entry point as well
- The return type `()` can be omitted for the unit type
- A program without a `main` compiles, but the link fails with
  `undefined symbol 'main'`
- A library that is entered from the host declares `@[no_main]` and has no
  `main` at all

## Comments

```mire
// Line comment

/! Block comment
   can span multiple lines
!/
```

- `//` comments reach the end of the line
- `/!` comments reach the matching `!/`
- The block comments do not nest: the first `!/` closes the comment

**Migration Note**: Since v3.11.38, `#` and `//!` are no longer valid comment syntax. Use `//` and `/! !/` only.

## Metadata Attributes

Attributes annotate declarations and are placed before them:

```mire
@[test]
pub fn test_add: () :bool { return true }

@[test][section("math")]
pub fn test_mul: () :bool { return true }

@[deprecated("use new_fn instead")]
pub fn old_fn: () { dasu("old") }

@[allow(dead_code)]
pub fn helper: () { dasu("helper") }

@[deny(unsafe)]
pub fn safe_only: () { dasu("safe") }
```

- **Simple**: `@[test]`
- **Chained**: `@[test][section("math")]`
- **Comma-separated**: `@[test, section("math")]`
- **With arguments**: `@[deprecated("message")]`
- **Contiguous lines** accumulate on the following declaration

## Modules

```mire
module my_module

// Declarations here belong to my_module
pub fn foo: () { dasu("foo") }
```

- `module name` declares a module namespace
- All the declarations that follow belong to it, until the next `module` or
  the end of the file
- A file without a `module` statement still works: the namespace comes from
  the path it is loaded with
- Modules can be nested via `load` (see the modules documentation)

## Source File Organization

```
project/
├── owl.toml              // Package manifest
├── mod.mire              // Entry point (the default of `entry`)
├── core/
│   └── utils.mire        // Internal modules
└── tests/
    └── test_main.mire    // Test files
```

- `owl.toml [project] entry` names the entry file. Its default is `mod.mire`
- `mire test` with no path falls back to `code/main.mire`, `code/main.mr`,
  `main.mire` and then `main.mr`
- Modules loaded via `load` from dependencies or `load!` for local files
