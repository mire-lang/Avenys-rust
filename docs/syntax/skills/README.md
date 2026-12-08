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

// Generic skill
pub skill Container[T] {
    fn len: (self) :i64
    fn get: (self index :i64) :T
}
```

- `pub skill` = exported
- The methods are declared with `fn name: (params) :return`
- `Self` stands for the type that implements the skill
- Generic parameters: `skill Name[T] { ... }`

## Implementation

```mire
impl Printable for Point {
    fn render: (self) :str {
        return "Point({self.x}, {self.y})"
    }
}

impl Comparable for i64 {
    fn equals: (self other :&i64) :bool {
        return self == other
    }

    fn less: (self other :&i64) :bool {
        return self < other
    }
}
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

// Implementing Detailed requires BOTH methods
impl Detailed for Point {
    fn describe: (self) :str {
        return "Point at ({self.x}, {self.y})"
    }

    fn detail: (self) :str {
        return "x={self.x}, y={self.y}"
    }
}
```

- `super ParentSkill` extends a parent skill
- The child skill inherits the methods of the parent
- Implementing the child requires the methods of the parent and of the child
- **Single inheritance only**

## Usage

```mire
// As a bound
pub fn print::it[T: Printable](x :T) {
    dasu(x.render())
}

// With several bounds
pub fn show::it[T: Comparable + Printable](x :T) {
    dasu(x.render())
}

// In the bounds of an impl block
impl[T: Printable] Container for Basket[T] {
    ...
}
```

- `T: Skill` in the generics of a function
- Several bounds: `T: Skill1 + Skill2`
- In an `impl` header: `impl[T: Skill] Skill for Type`

## Dispatch

```mire
set p = Point(3 4)
p.render()            // Static dispatch (known at compile time)
print::it(p)          // Monomorphized per concrete type

// Dynamic dispatch NOT supported
// No trait objects (dyn Trait)
```

- **Static dispatch only** - monomorphization
- No `dyn Trait`, no vtables
- Every concrete type gets specialized code

## Skills vs Struct Inheritance

| Aspect | Skills | Struct Inheritance |
|--------|--------|-------------------|
| Purpose | Behavior contracts | Data reuse |
| Methods | Required signatures | Optional (child adds) |
| Data | None | Inherits fields |
| Multiple | No | No |
| Dispatch | Static (monomorphized) | Static |

## Limitations

1. **The name of a method of a skill is one word** - a skill method cannot
   carry `::`, so the name is a plain word such as `render`
2. **No dynamic dispatch** - no `dyn Skill`
3. **No default implementations** - all methods required
4. **Single inheritance** - one `super` only
5. **No associated types** - use generics instead
6. **No async methods in skills** - use explicit async patterns
