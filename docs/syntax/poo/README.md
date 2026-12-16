# Object-Oriented Programming

## Structs

```mire
pub struct Point {
    x :i64,
    y :i64
}

pub struct Person {
    name :str,
    age :i32,
    email :str
}
```

- `pub struct` = public (exported)
- `struct` = private (module-internal)
- Fields: `name :type` separated by newlines or spaces
- No commas in field list

## Visibility of the Fields

```mire
pub struct Point {
    pub x :i64
    y :i64
}
```

- `pub` on a field makes it visible from every module
- A field without `pub` is private: it is seen from the module that declares
  the type, and from nowhere else
- A private field that another module reads or writes is rejected

## Construction

```mire
pub struct Point {
    x :i64
    y :i64
}

pub fn main: () {
    // Positional: the field order must match the declaration order
    set p = Point(3 4)

    // With type ascription
    set q = Point(3 4) :Point
}
```

- Positional: `Type(value ...)` — the values are in the order the fields were
  declared
- There is no named-field form: `Point(x: 3 y: 4)` is a syntax error, and so
  is `Point(x: 3, y: 4)`

## Methods (Instance Functions)

```mire
load mire::runtime::math

pub struct Point {
    x :i64
    y :i64
}

impl Point {
    pub fn dist: (self) :f64 {
        return runtime::math::sqrt((self.x * self.x + self.y * self.y) :f64)
    }
    
    pub fn translate: (self dx :i64 dy :i64) {
        set self.x = self.x + dx
        set self.y = self.y + dy
    }
}

pub fn main: () {
    set p = Point(3 4)
    set d = p.dist()
    p.translate(1 2)
}
```

- Inside `impl Type { ... }`
- First param: `self` (owned), `&self`, or `&mut self`
- Called with dot syntax: `obj.method(args)`
- `self` mutable allows field mutation

## Static / Associated Functions

```mire
pub struct Point {
    x :i64
    y :i64
}

impl Point {
    pub fn new: (x :i64, y :i64) :Point {
        return Point(x y)
    }
    
    pub fn origin: () :Point {
        return Point(0 0)
    }
}

pub fn main: () {
    set p = Point::new(3 4)
    set o = Point::origin()
}
```

- No `self` parameter
- Called via `Type::name(...)`
- Used for constructors, factories

## Struct Inheritance (extends)

```mire
pub struct Animal {
    name :str
}

pub struct Dog extends Animal {
    breed :str
}

impl Dog {
    pub fn greet: (self) :str {
        return self.name + " the " + self.breed
    }
}

set dog = Dog("Rex" "Labrador")
dasu(dog.greet())  // "Rex the Labrador"
```

- `extends Parent` for single inheritance
- Child inherits **all parent fields**
- Child inherits the **methods** of the parent
- Constructor accepts parent + child fields
- Parent fields accessible via `self` in child impl
- **Single inheritance only** (no multiple)

## Replacing a Method of the Parent (`override`)

A method of the child that has the same name as a method of the parent
replaces it, and it has to say so:

```mire
pub struct Animal {
    name :str
}

pub struct Dog extends Animal {
    breed :str
}

impl Animal {
    pub fn speak: (self) :str {
        return "..."
    }
}

impl Dog {
    override fn speak: (self) :str {
        return super.speak() + " woof"
    }
}

pub fn main: () {
    set dog = Dog("Rex" "Labrador")
    dasu(dog.speak())  // "... woof"
}
```

- The signature has to be the one of the parent, exactly: the same parameters
  and the same answer
- A method that replaces one of the parent without saying so is rejected
- `override` on a method the parent does not have is rejected
- `super.method()` reaches the method of the parent, with the object of the
  child as its receiver

## Field Access

```mire
pub struct Point {
    x :i64
    y :i64
}

pub fn main: () {
    // Write (requires mut on struct)
    set p = Point(3, 4) mut

    // Read
    set x = p.x
    set y = p.y

    // Write
    set p.x = 10
    set p.y = 20

    // Via reference
    set ref = &p
    set x_via_ref = ref.x  // Auto-deref
}
```

- Dot syntax: `obj.field`
- Auto-deref on `&T` / `&mut T`
- Write requires mutable binding

## Visibility

```mire
pub struct PublicStruct {  // Exported
    pub field :i64         // Exported field
    private_field :i64     // Module-internal
}

struct PrivateStruct {     // Module-internal
    field :i64
}
```

- `pub` on struct = exported
- `pub` on field = exported
- No `pub` = module-private

## Limitations

1. **Single inheritance only** - no multiple parents
2. **Overriding needs `override`** - a child method that replaces one of the
   parent has to be marked `override` and match the parent signature exactly;
   `super.method()` reaches the parent method
3. **No `protected` fields** - a field is either `pub` or private to the
   module that declares the type
4. **Struct inheritance dispatches statically** - a call on a concrete type
   reaches the method of that type directly; dynamic dispatch is the job of
   `dyn Skill`, not of struct inheritance
