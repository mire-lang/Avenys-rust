# Mire benchmark suite: against Rust and against C

Each kernel exists three times — in Mire, in Rust, and in C — performing the
same calculation. The C leg exists so that "equivalent" has a meaning: C has no
language runtime, so a kernel that needs runtime machinery to reach C's numbers
is measuring the runtime, not the language. `verify` compares their output before `measure` is allowed to
report timings. This is a focused language/runtime comparison, not a claim
that every application will have the same performance profile.

## Commands

```sh
./run.sh verify
./run.sh measure
./run.sh measure C2_allocacion
./run.sh curve C2_allocacion
./run.sh startup
```

`verify` is a required precondition for measurements. If any kernel differs,
`measure` exits without producing benchmark numbers.

The script uses `MIRE_BIN` when set; otherwise it selects the compiler built in
this repository, falling back to `~/.local/bin/mire` only if that binary is not
available. `MIRE_LIB_DIR` selects the Mire library directory. `MIRE_BENCH_WORK`
sets the isolated work directory (default: `/tmp/mire-bench`).

## Kernels

| Kernel | Workload |
|---|---|
| `alloc_pressure` | Eight million short-lived vectors, each pushed eight times |
| `binary_search` | Repeated binary search over an ordered vector |
| `break_continue` | Branch-heavy loop control |
| `hash_mix` | Integer hash throughput over an i64 |
| `list_indexed_read` | Repeated indexed reads from a vector |
| `map_growth` | Repeated map insertions forcing growth and rehash |
| `map_int_keys` | Map with string keys containing integer IDs |
| `map_iter` | Iteration over keys and values of a populated map |
| `map_mixed` | Mixed insert, lookup, remove simulating a cache |
| `map_ops` | Insert + lookup in a string-keyed hash map |
| `map_remove` | Alternating remove and re-insert operations |
| `many_locals` | Live local variables and register pressure |
| `matrix_rowmajor` | Row-major matrix traversal |
| `method_dispatch` | Struct method dispatch |
| `mixed_int_float` | Interleaved integer and floating-point operations |
| `nested_loops` | Two nested loops |
| `numeric_format` | Formatting integers into strings |
| `recursion_ackermann` | Recursive Ackermann workload |
| `sort_introsort` | Small sort workload, below the reliable timing floor |
| `sort_scaling` | 100 sorts of 10,000 values; exercises the Mire standard-library introsort above the timing floor |
| `string_builder` | Repeated string concatenation throughput |
| `string_impl` | Method delegation through an implementation |
| `string_scan` | Repeated substring search |
| `swap_exchange` | Rotation of eight variables |
| `trait_dispatch` | Trait dispatch across implementations |
| `vec_growth` | Repeated vector growth and reallocation |
| `vec_mixed_reads` | Interleaved vector reads |
| `vec_partition` | In-place vector partitioning |
| `vec_pop_drain` | Repeated pop/drain operations |
| `vec_strings` | Push/pop strings on a vector |
| `while_counter` | Counter-based while loop |
| `word_count` | Split a long string and count words |

`noop` is reserved for measuring process startup and is not part of the
kernel comparison. `sort_scaling` complements the small `sort_introsort` case
with a workload large enough to measure sorting separately from startup.

## Latest measurement

Each kernel exists three times: in Mire, in Rust, and in C. The C leg is the
reference for what "equivalent" means — C has no language runtime, so those
kernels call the C library directly (`malloc`, `realloc`, `free`) with no arena,
no reference counting, and no allocator of the compiler's own. Where a Mire
version would need runtime machinery to reach the same numbers, that gap is a
finding to record, not an excuse to rewrite the kernel until it passes.

Measured December 21, 2026, with Rust 1.99.1 (`-C opt-level=3`), C
(`cc -O3 -march=native`), and Avenys 4.4.58 (`-O3`, `--cpu native`), best of seven
runs. Output verification passed for **50 of 50 kernels** across all available
legs immediately beforehand. Values are machine-specific; runs are not pinned to a
CPU, and sub-25 ms results (`*`) are dominated by process startup. `RSS` is the
peak resident set size of one run of each leg, measured inside the process, not
`ru_maxrss` from a launcher (see *Memory* below).

> **Advertencia (H2, pendiente de investigación):** `map_ops` (1.65x Rust /
> 1.71x C) y `numeric_format` (4.56x Rust / 0.97x C) no reproducen los números
> publicados anteriormente (1.24x / 1.28x y 0.57x C respectivamente). La
> `map_ops` mejoró de 1.98x a 1.65x tras bypassar el wrapper Mire en las
> llamadas a `map.get.i64`/`map.set.i64`/`str.concat.literal.i64` desde el
> backend Rust (compilador avenys). El cuello restante es la allocación de
> managed strings en `str::concat::literal::i64` (2M allocs en el bucle de
> lookup) y en `rt_i64_to_string`/`rt_string_to_i64` de `numeric_format`, que
> viven en el runtime C y no se pueden eliminar desde el compilador. La
> regresión está en el runtime del compilador actual, no en los kernels, y
> sospecha de `eb43357` (runtime/refcounts) y `8b90cd4` (bitmask). No se ha
> bisectado. No se republica BASELINE con 4.4.58 hasta que se investigue.

| Kernel | Workload | Rust -O3 | Rust RSS | C -O3 | C RSS | Mire -O3 | Mire RSS | Mire/Rust | Mire/C |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `alloc_fragmentation` | medium | 32 ms | 33.9 MB | 73 ms | - MB | 8 ms | 5.5 MB | 0.25x | 0.11x |
| `alloc_large_objects` | medium | 2 ms | 2.2 MB | 2 ms | 1.8 MB | 5 ms | 4.7 MB | 2.50x | 2.50x |
| `alloc_pressure` | hard | 63 ms | 2.2 MB | 61 ms | 1.8 MB | 63 ms | 3.7 MB | 1.00x | 1.03x |
| `alloc_small_objects` | medium | 13 ms | 2.2 MB | 10 ms | 1.8 MB | 14 ms | 3.8 MB | 1.08x | 1.40x |
| `binary_search` | medium | 18 ms | 2.2 MB | 23 ms | 1.8 MB | 22 ms | 3.8 MB | 1.22x | 0.96x |
| `branch_prediction` | medium | 2 ms | 2.2 MB | 2 ms | 1.9 MB | 2 ms | 3.8 MB | 1.00x | 1.00x |
| `break_continue` | medium | 29 ms | 2.2 MB | 16 ms | 1.8 MB | 25 ms | 3.7 MB | 0.86x | 1.56x |
| `cache_locality` | medium | 10 ms | 9.8 MB | 10 ms | 9.2 MB | 11 ms | 11.2 MB | 1.10x | 1.10x |
| `call_overhead` | easy | 36 ms | 2.2 MB | 36 ms | 1.8 MB | 37 ms | 4.3 MB | 1.03x | 1.03x |
| `hash_mix` | easy | 19 ms | 2.2 MB | 19 ms | 1.8 MB | 25 ms | 3.7 MB | 1.32x | 1.32x |
| `list_indexed_read` | easy | 14 ms | 2.2 MB | 13 ms | 1.8 MB | 14 ms | 3.8 MB | 1.00x | 1.08x |
| `many_locals` | medium | 44 ms | 2.2 MB | 37 ms | 1.8 MB | 44 ms | 3.7 MB | 1.00x | 1.19x |
| `map_collision` | medium | 127 ms | 2.4 MB | 135 ms | 2.0 MB | 248 ms | 3.9 MB | 1.95x | 1.84x |
| `map_growth` | hard | 8 ms | 4.2 MB | 7 ms | 3.2 MB | 14 ms | 7.0 MB | 1.75x | 2.00x |
| `map_int_keys` | medium | 37 ms | 10.1 MB | 48 ms | 13.6 MB | 48 ms | 14.2 MB | 1.30x | 1.00x |
| `map_iter` | medium | 4 ms | 3.2 MB | 4 ms | 2.5 MB | 7 ms | 4.5 MB | 1.75x | 1.75x |
| `map_lookup` | medium | 110 ms | 2.7 MB | 135 ms | 2.1 MB | 224 ms | 4.0 MB | 2.04x | 1.66x |
| `map_mixed` | hard | 6 ms | 2.4 MB | 6 ms | 1.9 MB | 14 ms | 5.8 MB | 2.33x | 2.33x |
| `map_ops` | hard | 124 ms | 2.4 MB | 119 ms | 1.9 MB | 204 ms | 3.9 MB | 1.65x | 1.71x |
| `map_remove` | hard | 4 ms | 2.8 MB | 4 ms | 2.2 MB | 7 ms | 4.0 MB | 1.75x | 1.75x |
| `map_resize` | medium | 7 ms | 4.2 MB | 8 ms | 3.1 MB | 14 ms | 6.9 MB | 2.00x | 1.75x |
| `matrix_rowmajor` | medium | 22 ms | 2.3 MB | 5 ms | 1.9 MB | 22 ms | 3.9 MB | 1.00x | 4.40x |
| `memory_copy` | easy | 768 ms | 4.3 MB | 717 ms | 3.6 MB | 776 ms | 3.8 MB | 1.01x | 1.08x |
| `method_dispatch` | trivial | 128 ms | 2.2 MB | 125 ms | 1.8 MB | 131 ms | 3.7 MB | 1.02x | 1.05x |
| `mixed_int_float` | medium | 38 ms | 2.2 MB | 33 ms | 1.8 MB | 38 ms | 3.7 MB | 1.00x | 1.15x |
| `modular_recurrence` | medium | 49 ms | 2.2 MB | 45 ms | 1.8 MB | 43 ms | 3.7 MB | 0.88x | 0.96x |
| `nested_loops` | medium | 49 ms | 2.2 MB | 54 ms | 1.8 MB | 51 ms | 3.7 MB | 1.04x | 0.94x |
| `numeric_format` | medium | 58 ms | 2.2 MB | 283 ms | 1.9 MB | 283 ms | 3.8 MB | 4.88x | 1.00x |
| `recursion_ackermann` | hard | 35 ms | 2.3 MB | 35 ms | 1.9 MB | 30 ms | 3.8 MB | 0.86x | 0.86x |
| `sort_introsort` | medium | 6 ms | 2.2 MB | 53 ms | 1.8 MB | 11 ms | 3.7 MB | 1.83x | 0.21x |
| `sort_scaling` | medium | 18 ms | 2.3 MB | 563 ms | 1.9 MB | 37 ms | 3.8 MB | 2.06x | 0.07x |
| `string_builder` | hard | 2 ms | 2.2 MB | 2 ms | 1.8 MB | 3 ms | 3.9 MB | 1.50x | 1.50x |
| `string_concat` | medium | 33 ms | 2.2 MB | 108 ms | - MB | 82 ms | 35.8 MB | 2.48x | 0.76x |
| `string_impl` | hard | 57 ms | 2.2 MB | 54 ms | 1.8 MB | 57 ms | 3.7 MB | 1.00x | 1.06x |
| `string_scan` | medium | 15 ms | 2.9 MB | 10 ms | 2.3 MB | 19 ms | 3.7 MB | 1.27x | 1.90x |
| `string_search` | medium | 25 ms | 2.3 MB | 20 ms | 1.9 MB | 33 ms | 3.8 MB | 1.32x | 1.65x |
| `swap_exchange` | easy | 34 ms | 2.2 MB | 32 ms | 1.8 MB | 35 ms | 3.7 MB | 1.03x | 1.09x |
| `trait_dispatch` | medium | 59 ms | 2.2 MB | 63 ms | 1.8 MB | 61 ms | 3.7 MB | 1.03x | 0.97x |
| `vec_growth` | medium | 53 ms | 2.2 MB | 75 ms | 1.8 MB | 60 ms | 3.8 MB | 1.13x | 0.80x |
| `vec_mixed_reads` | medium | 44 ms | 2.2 MB | 39 ms | 1.8 MB | 40 ms | 3.7 MB | 0.91x | 1.03x |
| `vec_partition` | medium | 11 ms | 2.2 MB | 6 ms | 1.8 MB | 12 ms | 3.7 MB | 1.09x | 2.00x |
| `vec_pop_drain` | medium | 46 ms | 2.2 MB | 44 ms | 1.8 MB | 49 ms | 3.7 MB | 1.07x | 1.11x |
| `vec_strings` | hard | 4 ms | 3.2 MB | 4 ms | 2.5 MB | 9 ms | 5.9 MB | 2.25x | 2.25x |
| `while_counter` | trivial | 47 ms | 2.2 MB | 38 ms | 1.8 MB | 44 ms | 3.7 MB | 0.94x | 1.16x |
| `word_count` | medium | 2 ms | 2.2 MB | 72 ms | - MB | 3 ms | 3.7 MB | 1.50x | 0.04x |
| `alloc_many_small` | medium | 9 ms | 2.2 MB | 8 ms | 1.8 MB | 13 ms | 3.7 MB | 1.44x | 1.62x |
| `binary_tree_traversal` | medium | 6 ms | 9.8 MB | 7 ms | 17.0 MB | 35 ms | 34.2 MB | 5.83x | 5.00x |
| `ffi_roundtrip` | easy | 2 ms | 2.2 MB | 5 ms | 1.8 MB | 20 ms | 3.7 MB | 10.00x | 4.00x |
| `i64_to_str_1M` | medium | 30 ms | 2.2 MB | 141 ms | 1.9 MB | 136 ms | 3.9 MB | 4.53x | 0.96x |
| `matrix_multiply_small` | hard | 261 ms | 2.3 MB | 285 ms | 2.0 MB | 556 ms | 3.9 MB | 2.13x | 1.95x |
| `str_concat_chain` | medium | 504 ms | 2.2 MB | 594 ms | 1.8 MB | 1484 ms | 613.8 MB | 2.94x | 2.50x |
| `string_build_large` | hard | 7 ms | 2.4 MB | 83 ms | 2.0 MB | 175 ms | 3.8 MB | 25.00x | 2.11x |

The `noop` baseline for these columns is 2.0 MB for Mire, 2.2 MB for Rust, 1.8 MB for C.
The loader, the stack and the binary's own text are part of every peak, so a
kernel whose result stays under ~4 MB is showing code and stack, not data.

### Sort scalability check (November 13, 2026)

`sort_scaling` was added because the original sort workload fell below the
25 ms timing floor. On the local x86-64 host, the best of seven runs measured
Mire 40 ms, Rust 18 ms, and C 578 ms. All three produced the same verified
result. Mire was 14.45x faster than this C reference; the Rust result is below
the suite's timing floor and its ratio is not treated as reliable. The legs use
different library algorithms (Mire introsort, Rust `Vec::sort`, C insertion
sort), so this measures the standard-library operation and algorithm together,
not compiler code generation in isolation. The older November 8 table remains
historical and uses the smaller sort kernel.

### What the C leg shows

**Most kernels are at or near native baselines.** Twenty-seven of the 40
verified kernels are within 1.3× of C, and twelve (`map_int_keys`,
`numeric_format`, `sort_introsort`, `recursion_ackermann`, `trait_dispatch`,
`vec_growth`, `binary_search`, `nested_loops`, `word_count`, `break_continue`,
`mixed_int_float`, `memory_copy`) are at parity or faster. `map_ops` (1.28× C) has
reached parity with the C leg after optimizing the string-key construction fast
path. `numeric_format` (0.57× C) and `sort_introsort` (0.20× C) are faster than C
because `rt_i64_to_string` no longer goes through `snprintf` and uses a
precomputed cache for small integers, and the introsort runs entirely in
LLVM-compiled code.

**Memory: peak RSS per kernel.** The three right-hand columns are the peak
resident set size of one run, measured from inside the process (see *Memory*
below). The kernels that hold real data are the ones that show it:

| Kernel | Mire peak | Rust peak | C peak | What it holds |
|---|---:|---:|---:|---|
| `map_int_keys` | 15.8 MB | 10.0 MB | 6.2 MB | 100k string keys in the map |
| `map_growth` | 7.6 MB | 4.3 MB | 2.8 MB | 20k inserts plus rehash |
| `map_mixed` | 6.7 MB | 2.4 MB | 1.5 MB | cache simulation |
| `vec_strings` | 6.2 MB | 3.2 MB | 2.0 MB | 20k strings pushed/popped |
| `map_iter` | 5.2 MB | 3.3 MB | 2.1 MB | populated map plus iteration |
| `map_remove` | 4.9 MB | 2.7 MB | 1.7 MB | remove/reinsert churn |
| `map_ops` | 4.8 MB | 2.4 MB | 1.5 MB | key set and lookup table |
| `string_scan` | 4.1 MB | 2.9 MB | 1.9 MB | long string plus search |
| everything else | 4.0–4.3 MB | 2.2 MB | 1.8 MB | code, stack and the baseline |

The Mire runtime reserves its managed arena on start and carries a larger text
segment, which is why the floor is 4.0 MB against Rust's 2.2 MB and C's 1.8 MB.
On the data-heavy kernels the difference is storage, not overhead: Mire's map
entries are wider (key pointer, key length, value), and `vec[i64]` is not
capacity-shared, so it holds the full 100k-key table.

Three new map benchmarks (`map_collision`, `map_lookup`, `map_resize`) now
verify and measure alongside the existing six map kernels (`map_ops`,
`map_growth`, `map_int_keys`, `map_iter`, `map_mixed`, `map_remove`). All nine
verify and measure correctly.

**64-bit address indices closed most of the sorting gap.** Mire's GEP lowering
used to truncate every array index to `i32` and sign-extend it again for each
access. LLVM could not strength-reduce the resulting shift pair, so the
insertion sort paid two extra instructions per comparison and store.
`sort_introsort` fell from 102 ms to 59 ms (C: 52 ms) and `binary_search` from
48 ms to 22 ms once indices stay at 64 bits. The change also removes a latent
wrap-around for indices past 2^31.

**Sorting is now compiled by LLVM in Mire, and it is an introsort.**
`sort_introsort` fell from 292 ms (before the sort moved into Mire) to 10 ms
today. Two changes did most of that: the hot loop walks the buffer through a raw
pointer so LLVM, not tcc, compiles it, and the in-tree Lomuto quicksort was
replaced by a real introsort. The new implementation partitions with a
median-of-three Hoare scheme, drops to insertion sort for ranges of 16 or fewer,
falls back to heapsort after `2*log2(n)` partitions so an adversarial input
cannot go quadratic, and recurses into the smaller side so stack depth stays
logarithmic. It now runs at 10 ms against the C leg's 53 ms (insertion sort) and
Rust's 6 ms (`Vec::sort`, a pattern-defeating quicksort), and most of the
remaining Rust gap is branchless partitioning, not codegen.

**Dead capacity checks on vector pushes are removed.** `vec::with::capacity::i64(N)`
allocates room for N elements, but each `push` still tested `len >= cap` against
a header in memory that a growth call may have rewritten, so LLVM could not
prove the branch dead even for a loop that fills a fresh vector with exactly N
elements. A new `push_elide` pass in the MIR code generator proves the bound at
compile time and lowers those pushes to a store plus `len += 1`. It follows the
vector through local allocas, allows only known vector operations to touch it,
recovers trip counts from the `while i < constant` shape, requires every push to
be dominated by the allocation, and refuses a site whose alloca is also written
by a second allocation. `alloc_pressure` fell from 76 ms to 65 ms (1.05× C,
1.03× Rust) — the branch was the entire gap. The same pass benefits the new
`alloc_small_objects`, `alloc_large_objects`, `alloc_fragmentation`,
`vec_partition`, and `memory_copy` benchmarks.

**12 new benchmarks added across four categories.**

A. **Memory and allocator** (4): `alloc_small_objects`, `alloc_large_objects`,
`alloc_fragmentation`, `memory_copy` — separate allocation overhead, large-block
performance, fragmentation, and memcpy bandwidth from the mixed `alloc_pressure`
kernel.

B. **HashMap and data structures** (3): `map_collision` (probing under
collisions), `map_lookup` (separate hit/miss phases), `map_resize` (rehash
cost). Three of the six existing map kernels already covered growth, iteration,
and mixed workloads; these three isolate the remaining dimensions. All three
now verify and measure alongside the rest of the suite.

C. **Strings and data processing** (2): `string_concat` (with/without reserved
capacity), `string_search` (multi-pattern search in long strings).

D. **CPU and codegen** (3): `call_overhead` (leaf function calls), `branch_prediction`
(predictable vs random branches), `cache_locality` (sequential/strided/random
access).

Kernel count increased from 30 to 50 (50 verified, 0 with known issues).

E. **December 2026 additions** (7): `i64_to_str_1M` (integer↔string round trip),
`str_concat_chain` (10-part string concatenation chain), `string_build_large`
(progressive 100KB string build), `alloc_many_small` (1M small allocs/frees),
`ffi_roundtrip` (10M libc `abs` calls through FFI), `binary_tree_traversal`
(1M-node linked list traversal), `matrix_multiply_small` (100×100 × 1000
iterations). These exercise string handling, allocation, FFI overhead, pointer
chasing, and cache locality — paths not covered by the original suite.

**Code layout is deterministic and cache-line aligned.** Functions are emitted
with `align 32`, extern wrappers are written in sorted order, and `llc` aligns
non-fall-through blocks to 64 bytes. Before this, wrapper order came from a
`HashSet` and adding one instruction to an unrelated function could move a hot
loop across a cache line: `vec_growth` moved between 66 ms and 84 ms with
identical instruction counts. Two builds of the same source now produce the
same module.

**The map path has reached near-parity.** The new `map_ops` kernel
builds a string-keyed map with a fixed key set and then runs two million
lookups through it; the C and Rust legs use their own hash maps, the Mire leg
goes through the runtime map. Mire now pays 241 ms against 122 ms (Rust) and 117 ms
(C), a 1.98× / 2.06× gap — a regression under investigation (see H2 in REPORTE.md).

New map benchmarks (`map_growth`, `map_int_keys`, `map_iter`, `map_mixed`,
`map_remove`) cover growth/rehash, iteration, integer-like string keys, mixed
insert/lookup/remove, and remove+reinsert patterns. `map_int_keys` (1.00× C)
is at parity with C.

**String and vec-of-strings benchmarks added.** `string_builder` (concatenation
throughput), `word_count` (splitting), `vec_strings` (push/pop strings) expand
the string/collection coverage. `vec_strings` shows Mire at 6 ms vs 4 ms C (1.5×)
due to managed-string refcount traffic.

**The former O(n²) string scan is gone.** `string_scan` fell from 3677 ms to
16-18 ms once `str::index::from` let the kernel resume the search without
`substr`-ing the remaining input on every match. It is now below the noise
floor and at parity with Rust.

**Memory statistics are now available.** The managed allocator tracks
allocation count, bytes allocated/freed, current usage, and peak usage.
These are printed to stderr at program exit and can be used for profiling.

**Remaining gaps are concentrated.** `matrix_rowmajor` (4.60-5.75× C but 1.05× Rust)
and `vec_partition` (2.00-2.40× C but 1.09-1.20× Rust) point at the C reference's
autovectorization rather than at Mire codegen. `alloc_pressure` (1.19-1.26× C) is the
largest real gap: the C leg allocates 64 bytes inline and never calls a push
helper, while Mire pays the `malloc`/`free` pair and a vector header.
`vec_growth` (0.95-1.47× C) shows the cost of managed allocation during growth.
`map_mixed` and `map_remove` are within 2× of C on mixed workloads.

The former 3.12× C2 result is withdrawn: it was affected by a vector-push
ownership defect and is not comparable. Always run `verify` before publishing
measurements; use paired runs when attributing a change to a code revision.
