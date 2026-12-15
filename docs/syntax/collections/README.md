# Collections

## Vectors (`vec[T]`)

Dynamic arrays, heap-allocated.

```mire
load mire::vec

// Creation
set empty = [] :vec[i64] mut
set v = [1 2 3] :vec[i64]
set reserved = vec::with::capacity::i64(8)

// Operations
set push_source = [1 2 3] :vec[i64]
vec::push::i64(push_source 4) // Returns the new vector
vec::pop::i64(v)             // Shortens the vector and returns its last value
vec::get::i64(v 0)           // The value at an index
vec::set::i64(v 0 10)        // Changes the value in place
vec::len(v)                  // The length
vec::first::i64(v)           // The first value
vec::last::i64(v)            // The last value
vec::contains::i64(v 2)      // Whether the value is there
vec::index::i64(v 2)         // The index of the value, or -1
vec::remove(v 0)             // Removes an index, in place
vec::clear(v)                // Empties the vector, in place
vec::sort(v)                 // Sorts in place
vec::reverse(v)              // Returns the vector reversed
vec::unique(v)               // Returns the vector without duplicates
vec::slice(v 1 3)            // The elements at indices 1 and 2
vec::flatten(v)              // Flattens a vector of vectors
vec::concat(v empty)         // Appends the second one, in place
vec::clone(v)                // Copies the vector
vec::binary::search(v 2)     // Searches a sorted vector

set words = ["one" "two"] :vec[str]
vec::join(words ", ")        // Joins a vec[str] into a string
```

- The functions whose element type varies use that type in the name:
  `push::i64`, `get::str`, `set::str`, and so on
- `push` takes the vector by value and returns the new vector, so the call
  moves the vector: the old binding cannot be used afterwards. `pop` borrows
  the vector, shortens it in place, and returns the removed value
- `reverse`, `unique`, `slice`, `flatten` and `clone` return a new vector
- `set`, `remove`, `clear`, `sort` and `concat` change a vector in place and
  return nothing
- `slice` uses an exclusive upper bound: `vec::slice(v 1 3)` selects the
  elements at indices `1` and `2`

### Method Syntax (Sugar)

```mire
load mire::vec

set v = [1 2 3] :vec[i64]
v.get(0)               // vec::get::i64(v 0)
v.len()                // vec::len(v)
v.contains(2)          // vec::contains::i64(v 2)
```

- The compiler resolves the receiver and picks the function that fits
- The name of the method says the namespace it belongs to, and the segments
  are joined with `::`: `v.push::i64(4)`
- The receiver is passed the way the function declares it. `vec::push::i64`
  takes the vector by value, so `v.push(4)` moves `v` and the old binding
  cannot be used afterwards. Bind the result to get the new vector:

```mire
load mire::vec

set v = [1 2 3] :vec[i64] mut
set v = v.push(4)
```

## Maps (`map[K V]`)

Hash maps, heap-allocated.

```mire
load mire::map

// Creation
set m = {} :map[str i64] mut
set other = {} :map[str i64] mut

// Operations
map::set::i64(m "c" 3)         // Sets a value
map::get::i64(m "a")           // The value of a key
map::has(m "a")                // Whether the key is there
map::remove(m "a")             // Removes the key, in place
map::keys(m)                   // The keys, as a list
map::values::i64(m)            // The values, as a list
map::entries(m)                // The number of entries
map::len(m)                    // The size
map::is::empty(m)              // Whether it has no keys
map::merge(m other)            // Merges the second one into the first
```

The key of a map is a string. The value type selects the overload:
`map::get::i64` reads an integer value, while `map::get::str` reads a string
value. `map::get::i64` returns `0` when the key is not there.

`entries` counts the entries, it does not list them: it answers the same
number as `len`. The keys and the values are read separately with `keys` and
`values`, and both hand back a list.

The functions that change a map take it as a raw pointer, so the call
borrows the storage and the map stays usable afterwards:
`map::set::i64(m "c" 3)` changes `m` in place and `m` is not moved.

### Method Syntax

```mire
load mire::map

set m = {} :map[str i64]
m.get::i64("a")          // map::get::i64(m "a")
m.has("a")               // map::has(m "a")
m.len()                  // map::len(m)
```

## Arrays (`arr[T N]`)

Fixed-size arrays. The length is part of the type.

```mire
set a = [1 2 3 4 5] :arr[i64 5]

set x = a at 2        // Index, bounds checked
set y = a[2]          // The same
```

- The length is part of the type: `arr[i64 5]` is not `arr[i64 4]`
- An index outside the array stops the program with `index out of bounds`
- The functions of the `mire::arr` module take a pointer and a count, so
  they do not accept an array value directly

## Tuples (`(T1 T2)`)

A tuple is a value of several fields, in order. The type is written with the
types of the fields between parentheses:

```mire
fn make_pair: () :(i64 str) {
    return (1 "two")
}

pub fn main: () {
    set pair = make_pair()     // a (i64 str)
    set numbers = (1 2 3)      // a (i64 i64 i64)

    // The fields are read by their position
    set first = pair.0
    set second = pair.1

    // A tuple is taken apart where a binding is declared
    set (a b) = pair
}
```

- The fields are positional: they are not named, and the type of a tuple is
  the list of the types of its fields
- Two tuples are the same type when their fields have the same types in the
  same order: `(i64 str)` and `(str i64)` are different types
- A tuple is a structural value, not a named one: there is no `struct Pair`
  behind it
- The fields of a tuple are read with `.0`, `.1`, ... and written the same
  way when the tuple binding is `mut`
- A tuple is taken apart in a `set` or in a `match`:

```mire
set pair = (42 "answer")
set matched = false :bool mut

match pair {
    (number word) => { set matched = number == 42 }
}

return matched
```

## Boxes (`box`)

A `box` is a pointer-sized value that holds a value on the heap. The type is
written `box` or `box[T]`, where `T` is the type of the payload:

```mire
set b = 42 :box
set c = own::(42) :i64
```

- `box` is a **type**, not a function: `box(42)` is rejected with
  `Unknown function 'box'`
- `own::(x) :T` is the explicit allocation: it moves `x` to the heap and
  hands back a `box[T]`
- An ascription to a box type allocates as well: `x :box[T]` puts the value in
  a box, and the binding that held the value gives it up
- The payload is read back with `*b`, and written through with `*b = value`
- A box owns what it holds: the scope that declared it releases it, and the
  release walks the payload when the payload owns something of its own
- `drop::(b)` releases a box early. The value cannot be used afterwards
- A box that is still borrowed when its scope ends is rejected with `E0011`
  (`Cannot drop - value has active references`)
- A field of a struct or of an enum may carry a `box`, which is how a
  recursive type is written:

```mire
pub enum List {
    Nil
    Cons(head :i64, tail :box[List])
}
```

- The heap allocation of a value is written with the `own::` statement:
  `own::(42) :i64`. As a statement it allocates and releases at once, which
  is what a value that is built for its effect needs.
- The payload type may be a generic one: `box[T]` is a real heap cell, and a
  function may take one as a parameter

```mire
pub fn unbox[T]: (b :box[T]) :T { return *b }
```

A box participates in Mire's ownership rules. See
[Memory Ownership](../memory-ownership/README.md) for borrows, moves, and the
rules that apply when a box leaves its scope.

## Ownership of the collections

A vector, a map and a box own their storage outright: there is one owner at
a time, and handing the value over is a move. A plain assignment moves it,
and so does a call whose **parameter** takes the value by value.

```mire
load mire::vec

pub fn main: () {
    set values = [1 2 3] :vec[i64] mut
    set other = values      // moves `values`
    // vec::len(values)    // Error: Use after move - value was moved
}
```

The rule that decides is the **type of the parameter**, and not the type of
the argument:

| Parameter of the callee | What the call does |
|---|---|
| `vec[T]`, `map[K V]`, `box[T]` | Moves the argument. The callee owns it, and releases it when it returns unless it hands it on |
| `&T`, `&mut T` | Borrows the argument. The caller keeps the ownership |
| `ptr` | Borrows the storage. The caller keeps the ownership |
| `str` | Counts the holders. Both names stay usable |

A `ptr` parameter does not take the ownership over, even when the argument
is a collection: the map functions of the standard library take a `ptr`, so
`map::set::i64(m "c" 3)` changes the map in place and `m` stays usable.

```mire
load mire::map

pub fn main: () {
    set m = {} :map[str i64] mut
    map::set::i64(m "c" 3)
    // m is still usable: the parameter of map::set::i64 is a pointer.
}
```

A parameter of a collection type takes it over, and the callee releases it
when it returns — unless it hands it on, which a `return` does:

```mire
load mire::vec

pub fn with_four: (values :vec[i64]) :vec[i64] {
    return vec::push::i64(values 4)
}

pub fn main: () {
    set values = [1 2 3] :vec[i64] mut
    set values = with_four(values)   // the call moves `values`
    // vec::len(values) before the call: Error: the binding was moved
}
```

A string is not one of the types with a single owner: the runtime counts its
holders, so a string stays usable after it is passed by value, and the
callee does not release it.

See [Memory Ownership](../memory-ownership/README.md) for the whole model.

## Common Patterns

### Iteration

```mire
load mire::str

set vec = [10 20 30] :vec[i64]

for item in vec {
    dasu(str::from::i64(item))
}

for item, idx in vec {
    dasu("{idx}: {item}")
}
```

The index of the second form starts at `0`.

### Chaining

The functions that build a new vector return it, so a chain is a sequence of
calls where each one takes the result of the previous:

```mire
load mire::vec

set v = [1 2 2 3] :vec[i64]
set result = vec::reverse(vec::unique(v))
```

## Performance Notes

| Operation | Vec | Map | Array |
|-----------|-----|-----|-------|
| Read by index | O(1) | — | O(1) |
| Append | O(n) worst case | — | — |
| Insert/remove | O(n) | — | — |
| Search | O(n) | O(1) avg | O(n) |
| Memory | heap | heap | stack |

- Vector growth may reallocate and copy the buffer; reserve capacity with
  `vec::with::capacity::i64` when the size is known
- Map operations hash the key
- Arrays live in the stack frame and are copied on assignment
