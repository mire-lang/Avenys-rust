# Collections

## Vectors (`vec[T]`)

Dynamic arrays, heap-allocated.

```mire
load mire::vec

// Creation
set v = [] :vec[i64] mut
set v = [1 2 3] :vec[i64]  // Immutable literal
set v = vec::with::capacity::i64(8)

// Operations
vec::push::i64(v, 4)         // Returns a new vector
vec::pop::i64(v)             // Removes the last one, returns it
vec::get::i64(v, 0)          // The value at an index
vec::set::i64(v, 0, 10)      // Returns a new vector
vec::len(v)                  // The length
vec::first::i64(v)           // The first value
vec::last::i64(v)            // The last value
vec::contains::i64(v, 2)     // Whether the value is there
vec::index::i64(v, 2)        // The index of the value, or -1
vec::remove(v, 0)            // Removes an index
vec::clear(v)                // Empties the vector
vec::sort(v)                 // Sorts in place
vec::reverse(v)              // Returns the vector reversed
vec::unique(v)               // Returns the vector without duplicates
vec::slice(v, 1, 3)          // The sub-vector [1..3]
vec::flatten(v)              // Flattens a vector of vectors
vec::concat(v1, v2)          // Appends the second one
vec::clone(v)                // Copies the vector
vec::binary::search(v, 2)    // Searches a sorted vector
vec::join(v, ", ")           // Joins the values into a string
```

- The functions that carry a value take the type of that value: `push::i64`,
  `get::str`, `set::str`, ...
- A function that changes the vector returns the new one; the caller keeps
  the old value until it assigns the result.

### Method Syntax (Sugar)

```mire
set v = [1 2 3] :vec[i64] mut
v.push(4)              // vec::push::i64(v, 4)
v.get(0)               // vec::get::i64(v, 0)
v.len()                // vec::len(v)
v.contains(2)          // vec::contains::i64(v, 2)
```

- The compiler resolves the receiver and picks the function that fits
- The name of the method says the namespace it belongs to, and the segments
  are joined with `::`: `v.push::i64(4)`

## Maps (`map[K V]`)

Hash maps, heap-allocated.

```mire
load mire::map

// Creation
set m = {} :map[str i64] mut

// Operations
map::set::i64(m, "c", 3)       // Returns a new map
map::get::i64(m, "a")          // The value of a key
map::get::str(m, "a")          // A string value
map::has(m, "a")               // Whether the key is there
map::remove(m, "a")            // Removes the key
map::keys(m)                   // The keys
map::values::i64(m)            // The values
map::entries(m)                // The entries
map::len(m)                    // The size
map::is::empty(m)              // Whether it has no keys
map::merge(m1, m2)             // Merges the second one into the first
```

### Method Syntax

```mire
set m = {} :map[str i64] mut
m.set::i64("b", 2)       // map::set::i64(m, "b", 2)
m.get::i64("a")          // map::get::i64(m, "a")
m.has("a")               // map::has(m, "a")
m.len()                  // map::len(m)
```

## Arrays (`arr[T N]`)

Fixed-size, stack-allocated, compile-time length.

```mire
load mire::arr

set arr = [1 2 3 4 5] :arr[i64 5]

// Access
set x = arr at 2        // Index (bounds checked)
set x = arr[2]          // Same

// Operations
arr::len(arr)           // The length
arr::first::i64(arr)    // The first value
arr::last::i64(arr)     // The last value
arr::contains::i64(arr 2)
arr::index::of::i64(arr 2)
arr::reverse::i64(arr)
arr::join(arr ", ")
```

- Length part of type: `arr[i64 5]` != `arr[i64 4]`
- Passed by value (copied)
- Bounds checking at runtime

## Boxes (`Box[T]`)

Heap-allocated single value, for recursive types.

```mire
set b = box(42) :Box[i64]
set x = *b              // Dereference

// Recursive type example
enum List[T] {
    Nil
    Cons(head :T, tail :Box[List[T]])
}

set list = List::Cons(1, box(List::Cons(2, box(List::Nil))))
```

- `box(value)` allocates on heap
- `*box` dereferences
- Used for recursive data structures

## Common Patterns

### Iteration

```mire
for item in vec {
    dasu(str::from::i64(item))
}

for item, idx in vec {
    dasu("{idx}: {item}")
}
```

### Chaining

The functions that change a vector return the new one, so a chain is a
sequence of calls where each one takes the result of the previous:

```mire
set result = vec::reverse(vec::unique(v))
```

## Performance Notes

| Operation | Vec | Map | Array |
|-----------|-----|-----|-------|
| Read by index | O(1) | — | O(1) |
| Append | O(n) | — | — |
| Insert/remove | O(n) | — | O(n) |
| Search | O(n) | O(1) avg | O(n) |
| Memory | heap | heap | stack |

- Vector append copies the buffer; reserve capacity with
  `vec::with::capacity::i64` when the size is known
- Map operations hash the key
- Arrays live in the stack frame and are copied on assignment
