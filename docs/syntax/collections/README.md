# Collections

## Vectors (`vec[T]`)

Dynamic arrays, heap-allocated.

```mire
load mire::vec

// Creation
set v = [] :vec[i64] mut
set v = [1 2 3] :vec[i64]
set v = vec::with::capacity::i64(8)

// Operations
vec::push::i64(v, 4)         // Returns the new vector
vec::pop::i64(v)             // Removes the last one and returns it
vec::get::i64(v, 0)          // The value at an index
vec::set::i64(v, 0, 10)      // Changes the value in place
vec::len(v)                  // The length
vec::first::i64(v)           // The first value
vec::last::i64(v)            // The last value
vec::contains::i64(v, 2)     // Whether the value is there
vec::index::i64(v, 2)        // The index of the value, or -1
vec::remove(v, 0)            // Removes an index, in place
vec::clear(v)                // Empties the vector, in place
vec::sort(v)                 // Sorts in place
vec::reverse(v)              // Returns the vector reversed
vec::unique(v)               // Returns the vector without duplicates
vec::slice(v, 1, 3)          // The sub-vector [1..3]
vec::flatten(v)              // Flattens a vector of vectors
vec::concat(v1, v2)          // Appends the second one, in place
vec::clone(v)                // Copies the vector
vec::binary::search(v, 2)    // Searches a sorted vector
vec::join(v, ", ")           // Joins a vec[str] into a string
```

- The functions that carry a value take the type of that value: `push::i64`,
  `get::str`, `set::str`, ...
- A function that builds a new vector returns it: `push`, `pop`, `reverse`,
  `unique`, `slice`, `flatten` and `clone`
- A function that changes the vector in place returns nothing: `set`,
  `remove`, `clear`, `sort` and `concat`

### Method Syntax (Sugar)

```mire
set v = [1 2 3] :vec[i64]
v.get(0)               // vec::get::i64(v, 0)
v.len()                // vec::len(v)
v.contains(2)          // vec::contains::i64(v, 2)
```

- The compiler resolves the receiver and picks the function that fits
- The name of the method says the namespace it belongs to, and the segments
  are joined with `::`: `v.push::i64(4)`
- The receiver is passed the way the function declares it. `vec::push::i64`
  takes the vector by value, so `v.push(4)` moves `v` and the old binding
  cannot be used afterwards. Bind the result to get the new vector:

```mire
set v = [1 2 3] :vec[i64]
set v = v.push(4)
```

## Maps (`map[K V]`)

Hash maps, heap-allocated.

```mire
load mire::map

// Creation
set m = {} :map[str i64] mut

// Operations
map::set::i64(m, "c", 3)       // Sets a value and returns the map
map::get::i64(m, "a")          // The value of a key
map::get::str(m, "a")          // A string value
map::has(m, "a")               // Whether the key is there
map::remove(m, "a")            // Removes the key, in place
map::keys(m)                   // The keys
map::values::i64(m)            // The values
map::entries(m)                // The number of entries
map::len(m)                    // The size
map::is::empty(m)              // Whether it has no keys
map::merge(m1, m2)             // Merges the second one into the first
```

The key of a map is a string. `map::get::i64` returns `0` when the key is
not there.

### Method Syntax

```mire
set m = {} :map[str i64]
m.get::i64("a")          // map::get::i64(m, "a")
m.has("a")               // map::has(m, "a")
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

## Boxes (`box`)

A `box` is a pointer-sized value that can hold a value on the heap. The type
is written `box`, and a value is put in one with a type ascription:

```mire
set b = 42 :box
```

- `box` is a **type**, not a function: `box(42)` is rejected with
  `Unknown function 'box'`
- A `box` cannot be read back yet: `*b` is rejected with
  `Cannot dereference non-reference type Box`
- A field of a struct or of an enum may carry a `box`, which is how a
  recursive type is written:

```mire
pub enum List {
    Nil
    Cons(head :i64, tail :box)
}
```

- The heap allocation of a value is written with the `own::` statement:
  `own::(42) :i64`. The statement is accepted by the front end, but the
  allocation is not lowered into the compiled code yet, so it has no effect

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

The index of the second form starts at `0`.

### Chaining

The functions that build a new vector return it, so a chain is a sequence of
calls where each one takes the result of the previous:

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
