# Memory Ownership

## Overview

Mire uses a **compile-time ownership model** integrated with an **arena allocator** at runtime. The type system tracks ownership; the runtime manages memory.

## Owned Values (Move Semantics)

A move takes the value of one binding into another one, and the source is
invalid afterwards:

```mire
set source = "hello" :str mut
move::(source) to destination

dasu(destination)   // OK
// dasu(source)      // Error: MSS Error: Use after move - value was moved
```

- `move::(source) to destination` moves the value
- The borrow checker reports `Use after move - value was moved` when the
  source is read after the move

### Who owns a value

A value has one owner or it counts its holders, and the difference decides
what a plain assignment does:

| Type | Owners | A plain assignment |
|------|--------|-------------------|
| `str`, `atomic[T]` | The runtime counts the holders | Both names stay usable |
| `vec[T]`, `map[K V]`, `box[T]` | One owner at a time | The value is moved |

A string and an atomic cell live in a counted block: the runtime knows how
many bindings hold them and frees the block when the last one lets go. Two
names may therefore hold the same string, and `set other = source` leaves
both usable.

A vector, a map and a box own their storage outright. Two names for one of
them would be two owners, and the value would be released twice, so binding
it to another name moves it:

```mire
load mire::vec

set values = [1 2 3] :vec[i64] mut
set other = values      // moves `values`

// vec::len(values)    // Error: MSS Error: Use after move - value was moved
dasu("the other name owns the vector now")
```

### Moving into a call

A parameter that takes a value **by value** takes it over: the caller gives
the ownership up, and the callee owns the value from the call on. The callee
releases it when it returns, unless it hands it on — by returning it, by
storing it in a global, by passing it by value to another call, or by
dropping it explicitly.

```mire
load mire::vec

pub fn consume: (values :vec[i64]) {
    // The vector belongs to this function now, and it is released here.
}

pub fn main: () {
    set values = [1 2 3] :vec[i64] mut
    consume(values)
    // vec::len(values)  // Error: the binding was moved into the call
}
```

A parameter that takes a value **by reference** (`&T`, `&mut T`) only
borrows it: the caller keeps the ownership, and the binding stays usable
afterwards.

### What takes the ownership over

The **type of the parameter** decides whether a call moves the value, and not
the type of the argument:

| Parameter of the callee | What the call does |
|---|---|
| `vec[T]`, `map[K V]`, `box[T]` | Moves the argument. The callee owns it, and releases it when it returns unless it hands it on |
| `&T`, `&mut T` | Borrows the argument. The caller keeps the ownership |
| `ptr` | Borrows the storage. The caller keeps the ownership |
| `str`, `atomic[T]` | Counts the holders. Both names stay usable |

The same storage reaches a function as a vector by value — and the callee
owns it — or as a raw pointer — and the program keeps the ownership.

A function of C follows the same rule. The parameter of the declaration
decides, and not the kind of the callee: a function of C that takes a vector
by value takes the ownership over, exactly as a function of Mire does. The
runtime is written against that contract — `rt_vecs_push_ptr` takes the
vector, adds a string to it, and hands the same storage back — and a
program that kept the ownership as well had two owners of one allocation.
The allocation was freed twice, and the runtime ended the process with
`double free detected in tcache 2`.

```mire
load mire::vec

extern fn rt_list_len: (list :ptr) :i64 lib "c"
extern fn rt_vecs_push_ptr: (list :vec[str], value :str) :vec[str] lib "c"

// The parameter is a vector, so the call moves the vector.
pub fn consume: (values :vec[i64]) {
    // The vector belongs to this function now, and it is released here.
}

// The parameter is a pointer, so the call borrows the storage and the
// caller keeps the ownership.
pub fn count: (values :ptr) :i64 {
    return rt_list_len(values)
}

pub fn main: () {
    set values = [1 2 3] :vec[i64] mut
    set n = count(values)
    consume(values)
    // vec::len(values)  // Error: the binding was moved into the call
}
```

## The fields of a struct

A constructor allocates the struct and stores the pointers it was given into
it. The struct keeps what it was given, so the binding that owns a value does
**not** release it while the struct is alive:

```mire
load mire::str

pub struct Bundle {
    pub name :str
}

fn build: (text :&str) :Bundle {
    set name = str::concat(text "!")
    set bundle = Bundle(name)
    // The scope of the function ends here, and `name` is still there: the
    // struct points at it.
    return bundle
}

pub fn main: () {
    set bundle = build("hello")
    dasu(bundle.name)   // "hello!"
}
```

- The value of a field stays with the struct. The scope that built the struct
  does not release it, or the struct would point at storage the allocator had
  already given back.
- The cost is that the value is **not released at all**: the compiler never
  destroys a struct, and a struct is a value that may be copied
  (`set other = bundle`), so there is no single owner that could release the
  fields. A heap value that lives in a field of a struct is leaked.
- A binding that was rebound after the struct was built keeps its new value:
  the old value is the one the struct holds, and it is not released.
- Keep the values that matter in a binding, in a global, or hand them to a
  function that takes the ownership over. A field of a struct is the one place
  where a value has no owner that lets it go.

## Borrowed References (Borrow Semantics)

```mire
set s = "hello" :str

set r = &s           // Shared borrow (&str)
set r2 = &s          // Multiple shared borrows OK

pub fn read: (r :&str) :str { return *r }
read(r)              // Borrow passed
// s still usable after
```

- `&T` = shared borrow (read-only)
- Multiple shared borrows allowed simultaneously
- Original owner remains accessible
- A borrow of a `mut` binding is exclusive, so a second one is rejected with
  `Multiple mutable references not allowed`

## Mutable Borrows

```mire
set s = "hello" :str mut
set r = &mut s       // Exclusive borrow (&mut str)

pub fn modify: (r :&mut str) {
    set *r = "changed"
}
modify(r)
// s accessible after borrow ends
```

- `&mut T` = exclusive borrow (read-write)
- **Only one mutable borrow at a time**
- No shared borrows while mutable borrow exists
- No mutable borrows while shared borrows exist

## Borrow Checker Rules

| Scenario | Allowed? |
|----------|----------|
| Multiple `&T` | Yes |
| One `&mut T` | Yes |
| `&mut T` + any `&T` | No |
| Two `&mut T` | No |

## Function Parameter Modes

```mire
// By value (move) - consumes ownership
pub fn consume: (s :str) {
    dasu(s)
}

// By shared reference - read only
pub fn read: (r :&str) {
    dasu(*r)
}

// By mutable reference - can modify
pub fn write: (r :&mut str) {
    set *r = "written"
}
```

**Design Rule**: Prefer `&str` if function doesn't destroy/consume the value.

A parameter by value owns the value for the length of the call. A vector, a
map and a box are released by the callee when it returns — unless the callee
hands the value on, which a `return` does. A string is not released by the
callee: the runtime counts its holders, and the caller still holds one.

## Return Values

```mire
pub fn create: () :str {
    return "new string"  // Returns owned value
}

pub fn get_ref: (s :&str) :&str {
    return s  // Returns borrowed reference (tied to input lifetime)
}
```

- Returning owned = move to caller
- Returning reference = borrow tied to parameter (enforced by compiler)

## Runtime Memory Management

### Arena Allocator

- Single 1GB `mmap` + 9 size-class free lists (16..4096 bytes)
- All strings/structs allocated from arena
- On `refs == 0`: block returns to free list
- `rt_managed_cleanup_all` uses `munmap` at exit

### Refcounting

- Each managed string has `refs` counter
- `rt_managed_retain` increments, `rt_managed_free` decrements
- When `refs` reaches 0: block returned to free list
- Container storage (`vec`, `map`) retains elements

### Drop (MIR Level)

```mir
MirOp::Drop(value)  // Explicit drop inserted by borrowck/lowering
```

- Inserted on: reassignment, scope exit, return
- Codegen per tier:
  - `Full`: no-op (arena handles)
  - `Minimal`: `rt_managed_free`
  - `None`: `free`

## Heap Boxes

A `box[T]` is the one value that owns a block of the heap directly:

```mire
set b = own::(42) :i64   // the allocation
set v = *b               // the payload
set *b = 7               // written through the box
drop::(b)                // released early
```

- The box is unique: there is one owner, and the scope that declared it
  releases it when it ends
- The release walks the payload when the payload owns something of its own
  (a string, a vector, a map or another box), so a chain of boxes is
  released as a whole
- A box that is still borrowed when its scope ends is rejected with
  `E0011` (`Cannot drop - value has active references`): the same check an
  explicit `drop::` makes
- `drop::(b)` marks the value as moved, so reading it afterwards is
  rejected with `Use after move - value was moved`
- The payload type may be a generic one: a function may take a `box[T]`, and
  each instantiation owns a box of its own payload type
