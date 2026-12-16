# Threads & Shared Cells

> A thread of the program's own, and the cell that carries a value between two
> of them.

A thread is the compiler's own `thread::spawn`. The machine wants a plain
function pointer, and a Mire closure is a function reference together with an
environment the compiler allocates, so the compiler is the one that puts the
two together and hands them to the C library.

---

## Contents

- [Starting a thread](#starting-a-thread)
- [Waiting for a thread](#waiting-for-a-thread)
- [What a thread may not do](#what-a-thread-may-not-do)
- [The strings of a thread](#the-strings-of-a-thread)
- [The cell](#the-cell)
- [The cell is a handle](#the-cell-is-a-handle)
- [The lifetime of a cell](#the-lifetime-of-a-cell)
- [Errors](#errors)

---

## Starting a thread

`thread::spawn(body)` starts a thread and answers its handle. The body is
written inline as a closure with no parameters:

```mire
set worker = thread::spawn(() => {
    return 42
})
```

The body may also be a named function of the program, used as a value:

```mire
fn worker_body: () :i64 {
    return 42
}

set worker = thread::spawn(worker_body)
```

The rules of the body:

- It takes **no parameters**. A thread that needs data takes it from the
  capture of its closure, not from an argument.
- It answers an **`i64`**. The number the thread answered is what the join
  hands back, so a thread that answers nothing has no answer to hand back.
- It may be a closure or a named function. A generic function and an `extern
  fn` are not functions the thread can run.

---

## Waiting for a thread

`thread::join(tid)` waits for the thread to end and answers the number it
returned:

```mire
set worker = thread::spawn(() => {
    return 42
})
set answer = thread::join(worker)   // 42
```

The join answers `-1` when the thread could not be joined.

---

## What a thread may not do

A thread runs on a stack of its own. It may not keep a reference into the
stack of the function that started it, because that stack is gone by the time
the thread reads it, and it may not use a raw pointer, because the compiler
cannot tell what the pointer points at.

Both are rejected before the program is built, with `E0013`:

```mire no-check
// Rejected: the thread borrows the stack of the function that started it.
set counter = 0 mut
set worker = thread::spawn(() with (&mut counter) => {
    return counter
})
```

```mire no-check
// Rejected: a raw pointer may point at the stack of another thread.
set worker = thread::spawn(() => {
    set address = (42 :ptr)
    return 1
})
```

The compiler works out which stack a borrow belongs to, and follows the
closures a thread captures: a closure that borrows the stack of the function
that started the thread is refused as well, even when the thread itself never
mentions the borrow.

A **global** is not on any stack — it lives for as long as the program does —
so a thread may borrow one.

---

## The strings of a thread

A thread may make strings of its own. The strings of a program live in the
arena of the managed allocator, and the arena is shared state: the place in
it, the lists of the free blocks and the counters.

The allocator takes a lock for the short part of the work — the place in the
arena, the list of the free blocks, the counters — and does not take it for
the copy of the bytes of a string, which belong to the block that was just
handed out. Two threads that make strings at the same time therefore get
strings of their own, and each one of them keeps what it wrote:

```mire
load mire::pal::thread
load mire::str

fn make_strings: (count :i64) :i64 {
    set index = 0 :i64 mut
    set total = 0 :i64 mut
    while index < count {
        set text = "a string that is made in a thread " + str::from::i64(index)
        set total += str::len(text)
        set index += 1
    }
    return total
}

set expected = make_strings(2000)
set first = thread::spawn(() => { return make_strings(2000) })
set second = thread::spawn(() => { return make_strings(2000) })
set one = thread::join(first)
set two = thread::join(second)
// one == expected && two == expected
```

A **collection** of a thread is not shared either: a vector or a map that one
thread builds belongs to that thread, and the other thread has to build one
of its own. The compiler does not let a vector cross from one thread to
another, because the ownership of a collection is a move and a move across a
thread boundary is not a move the compiler can check.

What a thread may **not** do is reach into the collection of another thread
through a raw pointer or a borrow. The compiler refuses both, for the reason
it refuses a reference into the stack of another thread: the collection may
be gone by the time the other thread reads it.

---

## The cell

The way to share a value with a thread is the cell. It lives on the heap and
it has a lock of its own, so a read of it and a write of it cannot happen at
the same time as another thread's read or write.

The type is written `atomic[T]`, and the cell is made and read through the
platform layer:

```mire
load mire::pal::thread

set cell = mire::pal::thread::atomic::new::i64(0)
set worker = thread::spawn(() => {
    mire::pal::thread::atomic::store::i64(cell 42)
    return 0
})
thread::join(worker)
dasu(str(mire::pal::thread::atomic::load::i64(cell)))   // 42
```

The API of the platform layer:

| Function | Description |
|----------|-------------|
| `atomic::new::i64(value)` | A cell with a whole number in it |
| `atomic::new::f64(value)` | A cell with a number with a fraction in it |
| `atomic::load::i64(cell)` | The whole number the cell holds |
| `atomic::load::f64(cell)` | The number with a fraction the cell holds |
| `atomic::store::i64(cell value)` | Write a whole number into the cell |
| `atomic::store::f64(cell value)` | Write a number with a fraction into it |

The write is indivisible: a thread that reads the cell while the write is
going on reads the number that was there before or the number that is there
after, never a half of either.

The cell may also be handed to a function of the program, the same way any
other value is:

```mire
load mire::pal::thread

fn bump: (cell :atomic[i64], amount :i64) :i64 {
    mire::pal::thread::atomic::store::i64(cell amount)
    return amount
}
```

---

## The cell is a handle

The program holds the **address** of the cell, and the payload lives behind
it. The address never changes, so a cell can be handed to a thread without
copying the payload.

The cell is shared, so it counts its holders. The program may hold the same
cell in more than one place, and the cell frees itself when the last holder
lets go of it:

```mire
load mire::pal::thread

set cell = mire::pal::thread::atomic::new::i64(0)
set alias = cell                       // one more holder of the same cell
mire::pal::thread::atomic::store::i64(alias 42)
dasu(str(mire::pal::thread::atomic::load::i64(cell)))   // 42
```

---

## The lifetime of a cell

A cell that a thread uses has to outlive the thread. The scope that declared
the cell releases it when it ends, so the thread has to be joined before that
scope ends:

```mire
load mire::pal::thread

set cell = mire::pal::thread::atomic::new::i64(0)
set worker = thread::spawn(() => {
    mire::pal::thread::atomic::store::i64(cell 42)
    return 0
})
thread::join(worker)      // the thread is done before the cell goes away
```

A thread that is never joined may still be running when the cell is
released. The compiler cannot know that, so it is the program that has to
join the thread.

---

## Errors

| Code | Meaning |
|------|---------|
| `E0013` | The body of the thread borrows the stack of the function that started it, or uses a raw pointer |

---

## What is still not safe

The allocator of the strings is safe to share between threads, and the cell
is safe by its own lock. Two things are not:

- **The collections of the program are not shared.** A vector or a map
  belongs to the thread that made it, and a thread that needs one makes its
  own.
- **The writes of the standard streams are not atomic.** A write goes
  straight to the descriptor, and a write of more than a pipe buffer may be
  split into pieces by the kernel. Two threads that write to the same stream
  at the same time may have their pieces interleaved. A program that wants
  a line to arrive whole writes it under a lock of its own, or writes it
  with a single call of at most the size of a pipe buffer.

---

## Related

- [Memory Ownership](../memory-ownership/README.md)
- [Closures](../closures/README.md)
- [Error Handling](../error-handling/README.md)

---

## License

GNU General Public License v3.0
