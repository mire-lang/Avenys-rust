# Generics

## Function Generics

```mire
pub fn identity[T]: (x :T) :T {
    return x
}

// Explicit instantiation
set a = identity[i64](42)
set b = identity("hello")  // Inferred: T = str

// Multiple parameters
pub fn pick[A B]: (a :A, b :B) :A {
    return a
}
set p = pick[i64 str](10 "ten")
```

- `[T]` after the name declares the type parameters
- The arguments may be written out, `identity[i64](42)`, or inferred from the
  call
- Several parameters: `[A B V]`

## Struct Generics

```mire
pub struct Box[T] {
    value :T
}

pub struct Pair[A B] {
    first :A,
    second :B
}

// Usage
set box = Box[i64](42)
set pair = Pair[i64 str](1 "one")
```

- `[T]` in the declaration of the struct
- The fields may use the type parameters
- Instantiation: `Type[args](fields)`, with the fields in the order they were
  declared

## Enum Generics

```mire
pub enum Opt[T] {
    None
    Some(value :T)
}

// Usage
set opt = Opt.Some(42)
```

- `[T]` in the declaration of the enum
- The variants may use the type parameters
- The variant of a generic enum is built with the dotted form, `Opt.Some(42)`,
  and the type arguments are inferred from the payload

## Impl Blocks for Generics

```mire
impl[T] Box[T] {
    pub fn get: (self) :T {
        return self.value
    }
}

set b = Box[i64](42)
set v = b.get()
```

- `impl[T] Type[T] { ... }`
- The methods may use the type parameters
- The receiver is `self`, and its type is the type of the struct

## Skill Bounds

A type parameter may carry the skills a type has to have:

```mire
pub skill Printable {
    fn render: (self) :str
}

pub fn print::it[T: Printable](x :T) {
    dasu(x.render())
}

// Several bounds
pub fn show::it[T: Printable + Comparable](x :T) {
    dasu(x.render())
}
```

- `T: Skill` after the type parameter
- Several bounds: `T: Skill1 + Skill2`
- The same bounds go in a declaration, in an `impl` block and in a function

## Impl Bounds

```mire
impl[T: Printable] Container for Basket[T] {
    fn render: (self) :str {
        return "basket"
    }
}
```

- `impl[Bounds] Skill for Type { ... }`
- The type parameters of the `impl` block are the ones of the type

## Generic Method Calls

```mire
set box = Box[i64](42)
set val = box.get()  // Returns i64
```

- The methods of a generic type keep the type parameters of the type
- The call is monomorphized for the concrete type

## Limitations

1. **No `where` clause** - the bounds go after the type parameter
2. **A generic enum does not resolve in a pattern** - the arm of a `match` does
   not find the variant of `enum Opt[T]`
3. **A generic enum does not take explicit type arguments** - `Opt[i64].Some(42)`
   does not reach the code generator, while `Opt.Some(42)` does
