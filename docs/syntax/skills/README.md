# Skills (Traits/Interfaces)

A skill is a contract: it names the methods a type has to have. A type that
takes a skill as a bound is used through those methods.

## Declaration

```mire
// Simple skill
pub skill Printable {
    fn render: (self) :str
}

// Skill with several methods
pub skill Comparable {
    fn equals: (self other :&Self) :bool
    fn less: (self other :&Self) :bool
}
```

- `pub skill` = exported
- The methods are declared with `fn name: (params) :return`
- `Self` stands for the type that implements the skill
- A skill may take type arguments: `pub skill Container[Item] { ... }`

## Implementation

```mire
pub skill Printable {
    fn render: (self) :str
}

pub skill Comparable {
    fn equals: (self other :&Self) :bool
    fn less: (self other :&Self) :bool
}

pub struct Point {
    x :i64
    y :i64
}

pub struct Label {
    text :str
}

impl Printable for Point {
    fn render: (self) :str {
        return "Point({self.x}, {self.y})"
    }
}

impl Comparable for Label {
    fn equals: (self other :&Label) :bool {
        return self.text == other.text
    }

    fn less: (self other :&Label) :bool {
        return self.text < other.text
    }
}

pub fn main: () {}
```

- `impl Skill for Type { ... }`
- Every method of the skill has to be there
- `Self` in the skill becomes the implementing type

## Skill Inheritance (super)

```mire
pub skill Describable {
    fn describe: (self) :str
}

pub skill Detailed super Describable {
    fn detail: (self) :str
}

pub struct Point {
    x :i64
    y :i64
}

// Implementing Detailed requires BOTH methods
impl Detailed for Point {
    fn describe: (self) :str {
        return "Point at ({self.x}, {self.y})"
    }

    fn detail: (self) :str {
        return "x={self.x}, y={self.y}"
    }
}

pub fn main: () {}
```

- `super ParentSkill` extends a parent skill
- The child skill inherits the methods of the parent
- Implementing the child requires the methods of the parent and of the child
- **Single inheritance only**

## Usage

```mire
skill Printable {
    fn render: (self) :str
}

skill Comparable {
    fn equals: (self other :&Self) :bool
}

// As a bound
pub fn print::it[T: Printable]: (x :T) {
    dasu(x.render())
}

// With several bounds
pub fn show::it[T: Comparable + Printable]: (x :T) {
    dasu(x.render())
}

// In the bounds of an impl block
struct Basket[T] {
    item :T
}

impl[T: Printable] Printable for Basket[T] {
    fn render: (self) :str {
        return "basket"
    }
}
```

- `T: Skill` in the generics of a function
- The parameter list of the function follows the closing bracket:
  `pub fn print::it[T: Printable]: (x :T)`
- Several bounds: `T: Skill1 + Skill2`
- In an `impl` header: `impl[T: Skill] Skill for Type`
- The bound of a function is checked at the call site: `print::it(42)` is
  rejected with
  `Function 'print::it' requires 'T' to implement trait 'Printable'`
- A method of the skill is reachable through the bound: `x.render()` resolves
  to the method of the skill, and the call is monomorphized for the concrete
  type the caller passes
- The bound of an `impl` block is accepted, but it is not checked against
  the instantiation

## Dispatch

```mire
pub skill Printable {
    fn render: (self) :str
}

pub struct Point {
    x :i64
    y :i64
}

impl Printable for Point {
    fn render: (self) :str { return "point" }
}

pub fn print::it[T: Printable]: (x :T) {
    dasu(x.render())
}

set p = Point(3 4)
p.render()            // Static dispatch (known at compile time)
print::it(p)          // Monomorphized per concrete type
```

- **Static dispatch** - monomorphization
- Every concrete type gets specialized code
- The method of the skill is called on the concrete type: `p.render()`

## Trait Objects (`dyn Skill`)

A trait object holds a value behind the methods of a skill. The construction
is explicit: a value is never turned into a trait object on its own.

```mire
pub skill Printable {
    fn render: (self) :str
}

pub struct Point { x :i64, y :i64 }

impl Printable for Point {
    fn render: (self) :str { return "point" }
}

pub fn main: () {
    set p = Point(3 4)
    set obj = own::(p) :dyn Printable
    dasu(obj.render())   // "point"
}
```

- `own::(x) :dyn Skill` is the **only** way to build a trait object
- The payload has to implement the skill: `own::(x) :dyn Printable` is
  rejected with `Type StructNamed("Other") does not implement skill
  'Printable'` when the payload does not
- The conversion is never implicit: a value of a concrete type is not a
  trait object until it is built as one
- A trait object may be stored, passed to a function and returned:

```mire
pub skill Printable {
    fn render: (self) :str
}

pub struct Point {
    x :i64
    y :i64
}

impl Printable for Point {
    fn render: (self) :str { return "point" }
}

pub fn describe: (obj :dyn Printable) :str {
    return obj.render()
}
```

- The methods of the skill are the only ones reachable through the object: a
  method the skill does not declare is rejected with `Skill 'Printable' has
  no method 'missing'`
- The object carries the implementation of its payload, so two objects of the
  same skill reach different implementations:

```mire
pub skill Printable {
    fn render: (self) :str
}

pub struct Point {
    x :i64
    y :i64
}

pub struct Label {
    text :str
}

impl Printable for Point {
    fn render: (self) :str { return "point" }
}

impl Printable for Label {
    fn render: (self) :str { return "tag" }
}

set point = own::(Point(3 4)) :dyn Printable
set label = own::(Label("tag")) :dyn Printable
// point.render() is "point", label.render() is "tag"
```

- The type of a trait object is written `dyn Skill`, where `Skill` is the name
  of the skill

## Skills with Type Arguments

A skill may take type arguments: `skill Iterable[Item]`. The declaration
talks about them as placeholders, and an implementation binds them to the
types it uses.

```mire
pub skill Container[Item] {
    fn get: (self) :Item
}

pub struct Box {
    value :i64
}

impl Container for Box {
    fn get: (self) :i64 { return self.value }
}
```

- The type argument of the implementation is not written twice: it is read out
  of the signature of the method (`fn get: (self) :i64` binds `Item` to
  `i64`)
- A skill that uses the same argument in two places has to mean the same type
  in both, and an implementation that does not is rejected
- The skills the compiler knows — the skills of the operators, and the skills
  of the iteration — are part of the language and do not have to be declared

## Iteration (`Iterator` and `Iterable`)

Two skills of the language say how a collection is read: `Iterator` advances a
cursor, and `Iterable` hands one out. The compiler knows them, so a program
implements them for its own types without declaring them first.

```mire
load mire::vec

pub struct Cursor {
    items :vec[i64]
    index :i64
}

impl Iterator for Cursor {
    fn next: (self mut) :maybe[i64] {
        if self.index >= vec::len(self.items) { return mu }
        set value = self.items[self.index]
        set self.index = self.index + 1
        return some(value)
    }
}

pub struct Numbers {
    items :vec[i64]
}

impl Iterable for Numbers {
    fn iter: (self) :Cursor {
        return Cursor(self.items 0)
    }
}
```

- `next` takes the cursor **mutably** (`self mut`): it advances it. The
  receiver is a pointer to the object, so the cursor the loop holds is the
  one the method writes to
- `next` answers `some(item)` while the cursor has an item left, and `none`
  (written `mu`) when it is exhausted
- `iter` answers the cursor of the collection. It may answer a concrete
  cursor, as above, or a trait object of `Iterator`:

```mire
load mire::vec

pub struct Cursor {
    items :vec[i64]
    index :i64
}

impl Iterator for Cursor {
    fn next: (self mut) :maybe[i64] {
        if self.index >= vec::len(self.items) { return mu }
        set value = self.items[self.index]
        set self.index = self.index + 1
        return some(value)
    }
}

pub struct Numbers {
    items :vec[i64]
}

impl Iterable for Numbers {
    fn iter: (self) :dyn Iterator[i64] {
        return own::(Cursor(self.items 0)) :dyn Iterator[i64]
    }
}
```

- The item of the iteration is not written twice either: it is the item the
  cursor yields (`maybe[i64]` says the item is an `i64`)

## The Loop over an Iterable

A `for` over a collection that implements `Iterable` asks the cursor of the
collection for the items:

```mire
load mire::vec

pub struct Cursor {
    items :vec[i64]
    index :i64
}

impl Iterator for Cursor {
    fn next: (self mut) :maybe[i64] {
        if self.index >= vec::len(self.items) { return mu }
        set value = self.items[self.index]
        set self.index = self.index + 1
        return some(value)
    }
}

pub struct Numbers {
    items :vec[i64]
}

impl Iterable for Numbers {
    fn iter: (self) :Cursor {
        return Cursor(self.items 0)
    }
}

pub fn main: () {
    set numbers = Numbers([1 2 3])
    set total = 0 mut
    for value in numbers {
        set total = total + value
    }
}
```

- The loop does not consume the collection: the program may use it again
  after the loop
- When the type of the collection is known the cursor is a concrete value and
  the call reaches the implementation directly. When the collection is a
  trait object of `Iterable` the call goes through the vtable of the object,
  because the implementation behind it is only known at run time:

```mire
load mire::vec

pub struct Cursor {
    items :vec[i64]
    index :i64
}

impl Iterator for Cursor {
    fn next: (self mut) :maybe[i64] {
        if self.index >= vec::len(self.items) { return mu }
        set value = self.items[self.index]
        set self.index = self.index + 1
        return some(value)
    }
}

pub struct Numbers {
    items :vec[i64]
}

impl Iterable for Numbers {
    fn iter: (self) :Cursor {
        return Cursor(self.items 0)
    }
}

pub fn main: () {
    set numbers = own::(Numbers([1 2 3])) :dyn Iterable[i64]
    for value in numbers {
        dasu(value)
    }
}
```

- The loop may bind the index of the item, as it does over a vector:
  `for value, index in numbers { ... }`

## Skills vs Struct Inheritance

| Aspect | Skills | Struct Inheritance |
|--------|--------|-------------------|
| Purpose | Behavior contracts | Data reuse |
| Methods | Required signatures | Optional (child adds) |
| Data | None | Inherits fields |
| Multiple | No | No |
| Dispatch | Static (monomorphized), dynamic (`dyn Skill`) | Static |

## Limitations

1. **The name of a method of a skill is one word** - a skill method cannot
   carry `::`, so the name is a plain word such as `render`
2. **No default implementations** - all methods required
3. **Single inheritance** - one `super` only
4. **No associated types** - use generics instead
5. **No async methods in skills** - use explicit async patterns
6. **A trait object is not released yet** - the block of the object and its
   table stay in the heap when the scope that built them ends
