# Memory Ownership

## Overview

Mire uses a **compile-time ownership model** integrated with an **arena allocator** at runtime. The type system tracks ownership; the runtime manages memory.

## Owned Values (Move Semantics)

A move is explicit. The `move::` statement takes the value of one binding
into another one, and the source is invalid afterwards:

```mire
set source = "hello" :str mut
move::(source) to destination

dasu(destination)   // OK
// dasu(source)      // Error: MSS Error: Use after move - value was moved
```

- `move::(source) to destination` moves the value
- The borrow checker reports `Use after move - value was moved` when the
  source is read after the move
- A plain assignment does not move: `set other = source` leaves both names
  usable

## Borrowed References (Borrow Semantics)

```mire
set s = "hello" :str

set r = &s           // Shared borrow (&str)
set r2 = &s          // Multiple shared borrows OK

pub fn read(r :&str) :str { return *r }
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

pub fn modify(r :&mut str) { ... }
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
pub fn consume(s :str) { ... }

// By shared reference - read only
pub fn read(r :&str) { ... }

// By mutable reference - can modify
pub fn write(r :&mut str) { ... }
```

**Design Rule**: Prefer `&str` if function doesn't destroy/consume the value.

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
