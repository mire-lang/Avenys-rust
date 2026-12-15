# Modules

## Package Modules (load)

```mire
// From the dependencies of owl.toml
load mire::str
load kioto::fs
load kioto::crypto::hash

// Direct calls (no use! needed)
set s = str::from::i64(42)
set h = hash::sha256("hello")
```

- `load package::module` loads a module of a dependency
- Call it directly: `module::function(...)`
- No `use!` is needed. `use!` also works on a package module, so
  `use! str::from::i64(42)` compiles
- An alias on a `load` is rejected with E0018: `load mire as foo` is not part
  of the language

## Local Modules (load!)

```mire no-check
// Relative to the file that holds the load!
load! utils
load! common/helpers

// From the root of the project
load! /src/a/b/deep

// Usage requires use!
set result = use! utils::helper(42)
set other = use! deep::value()
```

- The path of a `load!` is written with `/` between bare identifiers. It is
  not written with `::`, and `./` is not part of the spelling
- A leading `/` resolves the path from the root of the project. Without it,
  the path resolves from the directory of the file that holds the `load!`
- The target may be a directory (`main.mire`, `main.mr`, `mod.mire`,
  `mod.mr`) or a file (`<name>.mire`, `<name>.mr`)
- **Must use `use!`** to call: `use! module::function(...)`
- A call without `use!` is rejected with E0005:
  `calls into module 'utils' require `use!``
- The nesting of `load!` statements is bounded at 64 levels, and the import
  graph at 4096 files

## Exports

```mire
// In a loaded module
module mymodule

pub fn public_fn: () {
    dasu("public")
}

fn private_fn: () {
    dasu("private")
}
```

- `pub` on a function, a type or an `impl` block is what a package module
  exposes. A declaration without `pub` is not part of the public surface of a
  package
- A `load!` brings the whole file, so a function without `pub` in a local
  file is reachable as well
- The `module` statement names the module. It is not written with `pub`:
  `pub module mymodule` is a syntax error

## owl.toml Exports

```toml
[exports]
mymodule = "core/mymodule"
strings = "core/strings"
```

- Maps a public name to a module path
- The consumer does: `load mylib::mymodule`

## Dependency Declaration

```toml
[dependencies]
mire = { path = "~/.owl/libs/mire" }
kioto = { path = "~/.owl/libs/kioto", version = "3.1.1" }
mylib = { path = "../my-lib" }
```

- `path` = local path or `~/.owl/libs/...`
- `version` optional (for registry)
- Transitive deps loaded automatically

## Module Namespaces

```mire
load mire::vec
load kioto::crypto::hash

// Package module
set v = [] :vec[i64] mut
vec::push::i64(v, 1)

// Nested module
set data = "hello"
hash::sha256(data)
```

- `package::module::function` call syntax
- The last segment of the path is the short name the module answers to

### Which name a module answers to

A `load` asks for a short namespace: the last segment of the path. `load
mire::pal::fs` asks for `fs`, and `load kioto::fs` asks for the same one.
Two modules may ask for the same short name, and the loader has to choose:

- The first module loaded under a name keeps it.
- A later module with the same name answers under its canonical path
  (`pal.fs`, `kioto.fs`, `tests.Modules.Namespace.fs`), and the loader records
  the duplicate.
- Both stay reachable: the short form follows the order the modules were
  loaded in, and the canonical path always names the module it spells.

The duplicate is reported as `W0050 duplicate_namespace`, a warning unless the
build denies it (`--deny W0050`). The compiler accepts the code either way, so
denying the warning turns an ambiguous program into a failed build.

The canonical path is the spelling to use when the name can be ambiguous,
because it does not depend on the order the modules were loaded in. A package
that has a module of its own for a category of the platform layer should say
`mire::pal::fs::exists` rather than `fs::exists`; the platform layer says the
same about its own categories, and the standard library reaches its runtime
bindings by `mire::aux::pal::` for the same reason.

A module that refers to itself by the name the load used follows the prefix it
was assigned, and the same goes for a `use!` call that names a loaded module:
the source spelling is rewritten to the prefix the module carries.

## Visibility Summary

| Declaration | Exported by a package? |
|-------------|------------------------|
| `pub fn` | Yes |
| `fn` | No |
| `pub struct` | Yes |
| `struct` | No |
| `pub enum` | Yes |
| `enum` | No |
| `pub skill` | Yes |
| `skill` | No |
| `module` | Names the module. `pub module` is a syntax error |

## Best Practices

1. **Use `load` for dependencies** - direct calls
2. **Use `load!` for local files** - requires `use!`
3. **Keep modules small** - single responsibility
4. **Name a module by its canonical path** when another module may ask for the
   same short name - the canonical path does not depend on load order
5. **Mark the exports with `pub`** - the rest of the package stays internal
