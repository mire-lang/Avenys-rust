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
set opt = Opt.Some(42)      // inferred: Opt[i64]
set named = Opt[str].Some("mire")  // explicit: Opt[str]
```

- `[T]` in the declaration of the enum
- The variants may use the type parameters
- The variant of a generic enum is built with the dotted form, `Opt.Some(42)`,
  and the type arguments are inferred from the payload
- The type arguments may also be written: `Opt[i64].Some(42)`
- A `match` arm names the variant the same way. With the type arguments left
  out, the arm inherits the instantiation from the matched value:
  `Opt.Some(value) => { ... }`. Writing them out, `Opt[i64].Some(value)`, is
  accepted as well
- Each concrete instantiation has its own payload layout and its own
  constructor, so `Opt[i64]` and `Opt[str]` differ in the width of the value
  they carry: an integer and a string pointer in this example

A payload-less variant still needs an instantiation to be constructed. Write it
explicitly when nothing in the expression determines the type argument:

```mire
pub enum Opt[T] {
    None
    Some(value :T)
}

set empty = Opt[i64].None
```

## Impl Blocks for Generics

```mire
pub struct Box[T] {
    value :T
}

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

A type parameter may carry the skills a type has to have. The bound goes
after the type parameter, and the parameter list of the function follows the
closing bracket:

```mire
pub skill Printable {
    fn render: (self) :str
}

pub fn print::it[T: Printable]: (x :T) {
    dasu(x.render())
}

// Several bounds
pub fn show::it[T: Printable + Comparable]: (x :T) {
    dasu(x.render())
}
```

- `T: Skill` after the type parameter
- Several bounds: `T: Skill1 + Skill2`
- The bound is checked at the call site: `print::it(42)` is rejected with
  `Function 'print::it' requires 'T' to implement trait 'Printable'`
- The methods of the skill are reachable through the bound: `x.render()` in the
  body resolves against the skill, and the call is monomorphized for the type
  the caller passes

## Impl Bounds

```mire
pub skill Printable {
    fn render: (self) :str
}

pub struct Basket[T] {
    value :T
}

impl[T: Printable] Printable for Basket[T] {
    fn render: (self) :str {
        return "basket"
    }
}

pub fn main: () {}
```

- `impl[Bounds] Skill for Type { ... }`
- The type parameters of the `impl` block are the ones of the type
- The bound is accepted, but it is not checked against the instantiation:
  `Basket[i64]` is accepted even though `i64` does not implement `Printable`

## Generic Method Calls

```mire
pub struct Box[T] {
    value :T
}

impl[T] Box[T] {
    pub fn get: (self) :T {
        return self.value
    }
}

set box = Box[i64](42)
set val = box.get()  // Returns i64
```

- The methods of a generic type keep the type parameters of the type
- The call is monomorphized for the concrete type

## Monomorphization

A generic declaration is compiled once per instantiation, and each
instantiation keeps the types of its own fields:

```mire
pub struct Box[T] {
    value :T
}

impl[T] Box[T] {
    pub fn get: (self) :T {
        return self.value
    }
}

set number = Box[i64](42)   // The field is an i64
set text = Box[str]("mire")  // The field is a string pointer
```

- A generic function is monomorphized for the type its arguments select:
  `fn first[T]: (items :vec[T]) :T` is compiled once per element type
- A generic struct has one layout per instantiation, so `Box[i64]` and
  `Box[str]` differ in the width of the value they carry
- A generic `impl` block is monomorphized per instantiation, and each
  receiver keeps the concrete type of its own field
- A generic enum has one payload layout per instantiation, and its variant
  resolves against the instantiation it is written with

## Generic Heap Boxes

A generic function may take and return a heap box. The type parameter is
inferred from the payload:

```mire
fn hold[T]: (value :T) :box[T] {
    return own::(value) :T
}

fn release[T]: (handle :box[T]) :T {
    return *handle
}

set number = hold(41)         // a box[i64]
set word = hold("mire")        // a box[str]
```

- `box[T]` is a real heap cell: the payload lives on the heap and the box is
  a pointer-sized handle
- The parameter type of a generic function is substituted with the concrete
  type of the instantiation, so `release(hold(41))` releases a `box[i64]`
- The payload may be written through the box: `set *handle = value`

## Limitations

1. **No `where` clause** - the bounds go after the type parameter
2. **A payload-less generic variant needs an explicit type argument** - write
   `Opt[i64].None`; there is no payload to infer the instantiation from
3. **A generic function cannot take a generic struct as its argument** - a
   parameter written `Box[T]` does not match the `Box[i64]` that the caller
   passes: the call is rejected with
   `expects StructNamed("Box[T]"), got StructNamed("Box[i64]")`. A generic
   function over a builtin aggregate such as `vec[T]` works, and so does one
   over the heap box `box[T]`
