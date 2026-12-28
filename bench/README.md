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
| `alloc_fragmentation` | Alternating allocations and frees of different sizes |
| `alloc_large_objects` | Allocations of large blocks (4 KB-1 MB) |
| `alloc_many_small` | 1M small allocations (16-64 bytes) and frees |
| `alloc_pressure` | Eight million short-lived vectors, each pushed eight times |
| `alloc_small_objects` | Millions of small allocations (16-64 bytes) followed by frees |
| `binary_search` | Repeated binary search over an ordered vector |
| `binary_tree_traversal` | 1M-node linked list built from a pool and traversed recursively |
| `branch_prediction` | Predictable vs random branches over the same data |
| `break_continue` | Branch-heavy loop control |
| `cache_locality` | Sequential vs random array access patterns |
| `call_overhead` | Millions of direct calls to small functions |
| `ffi_roundtrip` | 10M libc `abs` calls through FFI |
| `hash_mix` | Integer hash throughput over an i64 |
| `i64_to_str_1M` | 1M integer-to-text and parse round trips |
| `list_indexed_read` | Repeated indexed reads from a vector |
| `many_locals` | Live local variables and register pressure |
| `map_collision` | Colliding-key inserts and lookups in a hash map |
| `map_growth` | Repeated map insertions forcing growth and rehash |
| `map_i64_keys` | Scalar i64-key map through the runtime dictionary path |
| `map_int_keys` | Map with string keys containing integer IDs |
| `map_iter` | Iteration over keys and values of a populated map |
| `map_lookup` | Separate lookup hit and miss phases |
| `map_mixed` | Mixed insert, lookup, remove simulating a cache |
| `map_ops` | Insert + lookup in a string-keyed hash map |
| `map_remove` | Alternating remove and re-insert operations |
| `map_resize` | Repeated insertions forcing multiple map resizes |
| `matrix_multiply_small` | 100x100 matrix multiply, 1000 iterations |
| `matrix_rowmajor` | Row-major matrix traversal |
| `memory_copy` | Copying buffers of different sizes |
| `method_dispatch` | Struct method dispatch |
| `mixed_int_float` | Interleaved integer and floating-point operations |
| `modular_recurrence` | Loop-carried modular arithmetic recurrence |
| `nested_loops` | Two nested loops |
| `numeric_format` | Formatting integers into strings and parsing them back |
| `recursion_ackermann` | Recursive Ackermann workload |
| `sort_introsort` | Small sort workload, below the reliable timing floor |
| `sort_scaling` | 100 sorts of 10,000 values; exercises introsort above noise floor |
| `str_concat_chain` | Chain of ten integer-label concatenations, 1M iterations |
| `string_build_large` | Progressive ~100 KB string build |
| `string_builder` | Repeated string concatenation throughput |
| `string_concat` | Concatenation with and without reserved capacity |
| `string_impl` | Method delegation through an implementation |
| `string_scan` | Repeated substring search |
| `string_search` | Multi-pattern searches in long strings |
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
(`cc -O3 -march=native`), and Avenys 4.4.60 (`-O3`, `--cpu native`), best of
seven runs. Output verification passed for **53 of 53 comparison kernels**
across all available legs immediately beforehand. Values are machine-specific;
runs are not pinned to a CPU, and sub-25 ms results (`*`) are dominated by
process startup. `RSS` is the peak resident set size of one run of each leg,
measured inside the process, not `ru_maxrss` from a launcher (see *Memory*
below).

**Codegen update, December 28, 2026.** A fresh compiler build added a
conservative cached-length path for a fresh vector appended to in a canonical
unit-step loop. The vector header is still updated after each successful push,
and the allocation-failure path remains intact. In the full best-of-seven run,
`vec_growth` measured 59 ms in Mire, 56 ms in Rust, and 81 ms in C (1.37x
faster than C, 1.05x the Rust time). `bench/run.sh verify` matched all 54
kernels; `cargo test` passed 385 library tests and 22 CLI tests. This change is
in MIR code generation and does not modify either runtime implementation. The
table below remains the December 21 snapshot.

> **H2 resolved (4.4.60).** The gap on `map_ops` and `numeric_format` was in
> the runtime paths, not in the kernels: `map_ops` paid for managed-string
> allocation in `str::concat::literal::i64` on every lookup, and
> `numeric_format` for managed allocation/free plus the tcc-compiled
> `rt_i64_to_string`/`rt_string_to_i64`. Skipping the managed-allocator lock
> until a thread is spawned, flattening the alloc/free/ensure-managed paths,
> writing formatted digits directly, parsing integers without `strtoll`, and
> reading managed headers directly in `rt_string_concat` moved `map_ops` from
> 204 ms to 138 ms (1.13x Rust / 1.18x C), `numeric_format` from 283 ms to
> 124 ms (2.18x Rust / 0.45x C), `i64_to_str_1M` from 136 ms to 64 ms, and
> `str_concat_chain` from 1484 ms to 889 ms with RSS falling from 613.8 MB to
> 3.8 MB. The recovered `map_i64_keys` kernel (scalar i64 keys through the
> runtime dictionary path) is part of the verified suite at 19 ms (2.11x Rust
> / 1.19x C).

| Kernel | Workload | Rust -O3 | Rust RSS | C -O3 | C RSS | Mire -O3 | Mire RSS | Mire/Rust | Mire/C |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `alloc_fragmentation` | medium | 34 ms | 33.9 MB | 71 ms | - MB | 8 ms | 5.5 MB | 0.24x | 0.11x |
| `alloc_large_objects` | medium | 2 ms | 2.2 MB | 2 ms | 1.8 MB | 5 ms | 4.7 MB | 2.50x | 2.50x |
| `alloc_many_small` | medium | 8 ms | 2.2 MB | 8 ms | 1.8 MB | 12 ms | 3.7 MB | 1.50x | 1.50x |
| `alloc_pressure` | hard | 64 ms | 2.2 MB | 59 ms | 1.8 MB | 63 ms | 3.7 MB | 0.98x | 1.07x |
| `alloc_small_objects` | medium | 13 ms | 2.1 MB | 10 ms | 1.8 MB | 14 ms | 3.7 MB | 1.08x | 1.40x |
| `binary_search` | medium | 19 ms | 2.2 MB | 24 ms | 1.8 MB | 22 ms | 3.8 MB | 1.16x | 0.92x |
| `binary_tree_traversal` | medium | 5 ms | 9.8 MB | 7 ms | 17.0 MB | 8 ms | 19.0 MB | 1.60x | 1.14x |
| `branch_prediction` | medium | 2 ms | 2.3 MB | 2 ms | 1.9 MB | 3 ms | 3.8 MB | 1.50x | 1.50x |
| `break_continue` | medium | 30 ms | 2.2 MB | 16 ms | 1.8 MB | 25 ms | 3.7 MB | 0.83x | 1.56x |
| `cache_locality` | medium | 10 ms | 9.8 MB | 10 ms | 9.1 MB | 11 ms | 11.2 MB | 1.10x | 1.10x |
| `call_overhead` | easy | 36 ms | 2.2 MB | 35 ms | 1.8 MB | 36 ms | 4.3 MB | 1.00x | 1.03x |
| `ffi_roundtrip` | easy | 2 ms | 2.2 MB | 4 ms | 1.8 MB | 19 ms | 3.7 MB | 9.50x | 4.75x |
| `hash_mix` | easy | 19 ms | 2.2 MB | 20 ms | 1.8 MB | 25 ms | 3.7 MB | 1.32x | 1.25x |
| `i64_to_str_1M` | medium | 30 ms | 2.2 MB | 140 ms | 1.9 MB | 64 ms | 3.7 MB | 2.13x | 0.46x |
| `list_indexed_read` | easy | 15 ms | 2.2 MB | 13 ms | 1.8 MB | 15 ms | 3.7 MB | 1.00x | 1.15x |
| `many_locals` | medium | 44 ms | 2.2 MB | 37 ms | 1.8 MB | 44 ms | 3.7 MB | 1.00x | 1.19x |
| `map_collision` | medium | 125 ms | 2.4 MB | 134 ms | 2.0 MB | 164 ms | 3.9 MB | 1.31x | 1.22x |
| `map_growth` | hard | 8 ms | 4.2 MB | 7 ms | 3.2 MB | 11 ms | 7.0 MB | 1.38x | 1.57x |
| `map_i64_keys` | medium | 9 ms | 5.4 MB | 16 ms | 10.5 MB | 19 ms | 8.3 MB | 2.11x | 1.19x |
| `map_int_keys` | medium | 37 ms | 10.0 MB | 47 ms | 13.7 MB | 35 ms | 14.2 MB | 0.95x | 0.74x |
| `map_iter` | medium | 4 ms | 3.2 MB | 4 ms | 2.5 MB | 6 ms | 4.5 MB | 1.50x | 1.50x |
| `map_lookup` | medium | 108 ms | 2.7 MB | 133 ms | 2.1 MB | 161 ms | 4.0 MB | 1.49x | 1.21x |
| `map_mixed` | hard | 6 ms | 2.4 MB | 6 ms | 1.9 MB | 10 ms | 5.8 MB | 1.67x | 1.67x |
| `map_ops` | hard | 122 ms | 2.4 MB | 117 ms | 1.9 MB | 138 ms | 3.9 MB | 1.13x | 1.18x |
| `map_remove` | hard | 4 ms | 2.7 MB | 4 ms | 2.2 MB | 6 ms | 3.9 MB | 1.50x | 1.50x |
| `map_resize` | medium | 8 ms | 4.2 MB | 8 ms | 3.2 MB | 10 ms | 6.9 MB | 1.25x | 1.25x |
| `matrix_multiply_small` | hard | 259 ms | 2.3 MB | 284 ms | 2.0 MB | 584 ms | 4.0 MB | 2.25x | 2.06x |
| `matrix_rowmajor` | medium | 22 ms | 2.3 MB | 5 ms | 1.9 MB | 22 ms | 3.9 MB | 1.00x | 4.40x |
| `memory_copy` | easy | 772 ms | 4.3 MB | 726 ms | 3.7 MB | 779 ms | 3.8 MB | 1.01x | 1.07x |
| `method_dispatch` | trivial | 128 ms | 2.2 MB | 125 ms | 1.8 MB | 131 ms | 3.7 MB | 1.02x | 1.05x |
| `mixed_int_float` | medium | 38 ms | 2.2 MB | 33 ms | 1.8 MB | 38 ms | 3.7 MB | 1.00x | 1.15x |
| `modular_recurrence` | medium | 49 ms | 2.2 MB | 45 ms | 1.8 MB | 43 ms | 3.7 MB | 0.88x | 0.96x |
| `nested_loops` | medium | 50 ms | 2.2 MB | 54 ms | 1.8 MB | 52 ms | 3.7 MB | 1.04x | 0.96x |
| `numeric_format` | medium | 57 ms | 2.2 MB | 276 ms | 1.9 MB | 124 ms | 3.7 MB | 2.18x | 0.45x |
| `recursion_ackermann` | hard | 35 ms | 2.3 MB | 35 ms | 1.9 MB | 30 ms | 3.8 MB | 0.86x | 0.86x |
| `sort_introsort` | medium | 6 ms | 2.2 MB | 53 ms | 1.8 MB | 11 ms | 3.7 MB | 1.83x | 0.21x |
| `sort_scaling` | medium | 18 ms | 2.3 MB | 565 ms | 1.9 MB | 38 ms | 3.8 MB | 2.11x | 0.07x |
| `str_concat_chain` | medium | 502 ms | 2.2 MB | 590 ms | 1.8 MB | 889 ms | 3.8 MB | 1.77x | 1.51x |
| `string_builder` | hard | 2 ms | 2.2 MB | 2 ms | 1.8 MB | 3 ms | 3.9 MB | 1.50x | 1.50x |
| `string_build_large` | hard | 6 ms | 2.4 MB | 82 ms | 2.0 MB | 170 ms | 3.8 MB | 28.33x | 2.07x |
| `string_concat` | medium | 33 ms | 2.2 MB | 105 ms | - MB | 59 ms | 35.8 MB | 1.79x | 0.56x |
| `string_impl` | hard | 56 ms | 2.2 MB | 54 ms | 1.8 MB | 57 ms | 3.7 MB | 1.02x | 1.06x |
| `string_scan` | medium | 15 ms | 2.9 MB | 10 ms | 2.3 MB | 18 ms | 3.7 MB | 1.20x | 1.80x |
| `string_search` | medium | 25 ms | 2.3 MB | 20 ms | 1.9 MB | 32 ms | 3.8 MB | 1.28x | 1.60x |
| `swap_exchange` | easy | 34 ms | 2.2 MB | 32 ms | 1.8 MB | 35 ms | 3.7 MB | 1.03x | 1.09x |
| `trait_dispatch` | medium | 59 ms | 2.2 MB | 63 ms | 1.8 MB | 61 ms | 3.7 MB | 1.03x | 0.97x |
| `vec_growth` | medium | 53 ms | 2.2 MB | 75 ms | 1.8 MB | 60 ms | 3.8 MB | 1.13x | 0.80x |
| `vec_mixed_reads` | medium | 44 ms | 2.2 MB | 40 ms | 1.8 MB | 41 ms | 3.8 MB | 0.93x | 1.02x |
| `vec_partition` | medium | 10 ms | 2.2 MB | 6 ms | 1.8 MB | 11 ms | 3.7 MB | 1.10x | 1.83x |
| `vec_pop_drain` | medium | 47 ms | 2.2 MB | 45 ms | 1.8 MB | 48 ms | 3.7 MB | 1.02x | 1.07x |
| `vec_strings` | hard | 4 ms | 3.2 MB | 4 ms | 2.5 MB | 6 ms | 5.9 MB | 1.50x | 1.50x |
| `while_counter` | trivial | 47 ms | 2.2 MB | 38 ms | 1.8 MB | 44 ms | 3.7 MB | 0.94x | 1.16x |
| `word_count` | medium | 2 ms | 2.2 MB | 74 ms | - MB | 3 ms | 3.7 MB | 1.50x | 0.04x |

The `noop` baseline for these columns is 1.6 MB for Mire, 2.2 MB for Rust, 1.6 MB for C.
The loader, the stack and the binary's own text are part of every peak, so a
kernel whose result stays under ~5 MB is showing code and stack, not data.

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

**Most kernels are at or near native baselines.** Thirty-four of the 53
verified kernels are within 1.3× of C, and fourteen (`alloc_fragmentation`,
`binary_search`, `i64_to_str_1M`, `map_int_keys`, `modular_recurrence`,
`nested_loops`, `numeric_format`, `recursion_ackermann`, `sort_introsort`,
`sort_scaling`, `string_concat`, `trait_dispatch`, `vec_growth`, `word_count`)
are at parity or faster. Twenty-nine of the 53 are also within 1.3× of Rust.
`map_ops` pays 138 ms against 122 ms (Rust) and 117 ms (C), a 1.13× / 1.18×
gap. `numeric_format` (0.45× C) and `i64_to_str_1M` (0.46× C) are faster than
C after the direct integer formatter, manual parser and allocator fast path;
`sort_introsort` (0.21× C) runs entirely in LLVM-compiled code.

**Memory: peak RSS per kernel.** The three right-hand columns are the peak
resident set size of one run, measured from inside the process (see *Memory*
below). The kernels that hold real data are the ones that show it:

| Kernel | Mire peak | Rust peak | C peak | What it holds |
|---|---:|---:|---:|---|
| `string_concat` | 35.8 MB | 2.2 MB | - MB | growing strings without reserved capacity |
| `binary_tree_traversal` | 19.0 MB | 9.8 MB | 17.0 MB | 1M-node linked list (16 MB pool) |
| `map_int_keys` | 14.2 MB | 10.0 MB | 13.7 MB | 100k string keys in the map |
| `cache_locality` | 11.2 MB | 9.8 MB | 9.1 MB | working-set arrays |
| `map_i64_keys` | 8.3 MB | 5.4 MB | 10.5 MB | 100k scalar i64 keys |
| `map_growth` | 7.0 MB | 4.2 MB | 3.2 MB | 20k inserts plus rehash |
| `map_resize` | 6.9 MB | 4.2 MB | 3.2 MB | repeated rehashing |
| `vec_strings` | 5.9 MB | 3.2 MB | 2.5 MB | 20k strings pushed/popped |
| `map_mixed` | 5.8 MB | 2.4 MB | 1.9 MB | cache simulation |
| everything else | 3.7-4.7 MB | 2.1-2.3 MB | 1.8-2.0 MB | code, stack and the baseline |

The Mire runtime reserves its managed arena on start and carries a larger text
segment, which is why the floor is around 3.7 MB against Rust's 2.2 MB and C's
1.8 MB (the measured `noop` baselines are 1.6 / 2.2 / 1.6 MB). On the
data-heavy kernels the difference is storage, not overhead: Mire's map entries
are wider (key pointer, key length, value), and `vec[i64]` is not
capacity-shared, so it holds the full 100k-key table. `str_concat_chain` now
stays at the floor (3.8 MB, down from 613.8 MB) once the intermediate
concatenation is bound to a local name and released at each step.

The nine string-keyed map kernels (`map_ops`, `map_growth`, `map_int_keys`,
`map_iter`, `map_mixed`, `map_remove`, `map_collision`, `map_lookup`,
`map_resize`) verify and measure alongside the recovered `map_i64_keys`
scalar-key kernel; all ten verify and measure correctly.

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

Kernel count increased from 30 to 43 with these twelve benchmarks, then to 53
with the seven December workloads and the recovered `map_i64_keys` kernel
(53 verified, 0 known issues).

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

**The map path is at parity with the native baselines.** The `map_ops` kernel
builds a string-keyed map with a fixed key set and then runs two million
lookups through it; the C and Rust legs use their own hash maps, the Mire leg
goes through the runtime map. Mire pays 138 ms against 122 ms (Rust) and 117 ms
(C), a 1.13× / 1.18× gap: the 4.4.59 backend bypass of the catalog wrapper
took it from 244 ms to 204 ms, and the 4.4.60 allocator lock bypass and
flattened managed paths took it to 138 ms. `map_i64_keys` reaches 19 ms
(2.11× Rust / 1.19× C) through the runtime dictionary scalar-key path.

New map benchmarks (`map_growth`, `map_int_keys`, `map_iter`, `map_mixed`,
`map_remove`) cover growth/rehash, iteration, integer-like string keys, mixed
insert/lookup/remove, and remove+reinsert patterns. `map_int_keys` (0.74× C)
is faster than C at the current revision.

**String and vec-of-strings benchmarks added.** `string_builder` (concatenation
throughput), `word_count` (splitting), `vec_strings` (push/pop strings) expand
the string/collection coverage. `vec_strings` shows Mire at 6 ms vs 4 ms C (1.5×)
due to managed-string refcount traffic. `i64_to_str_1M` (64 ms, 2.13× Rust /
0.46× C) and `numeric_format` (124 ms, 2.18× Rust / 0.45× C) exercise the
optimized formatter and parser; `str_concat_chain` measures ten concatenations
per iteration and stays at the baseline RSS now that each step releases its
temporary. `string_build_large` (170 ms vs 82 ms C) still pays a copy per
append because the concatenation path allocates a new block instead of growing
in place.

**The former O(n²) string scan is gone.** `string_scan` fell from 3677 ms to
16-18 ms once `str::index::from` let the kernel resume the search without
`substr`-ing the remaining input on every match. It is now below the noise
floor and at parity with Rust.

**Memory statistics are now available.** The managed allocator tracks
allocation count, bytes allocated/freed, current usage, and peak usage.
These are printed to stderr at program exit and can be used for profiling.

**Remaining gaps are concentrated.** `matrix_rowmajor` (4.40× C but 1.00× Rust)
and `matrix_multiply_small` (2.06× C, 2.25× Rust) point at the C reference's
autovectorization more than at Mire codegen. `string_build_large` (2.07× C but
28.33× Rust) shows the quadratic copy of append without in-place growth, and
`ffi_roundtrip` (4.75× C, 9.50× Rust) is dominated by the non-inlined FFI
wrapper (both legs are near the 25 ms noise floor). `alloc_large_objects`
(2.50× C, 5 ms) is also near the noise floor. `string_concat` holds 35.8 MB
peak RSS because the unreserved-capacity scenario grows a string across the
scenario; its timing is 59 ms against 33 ms Rust and 105 ms C. `map_mixed` and
`map_remove` remain within 2× of C on mixed workloads.

The former 3.12× C2 result is withdrawn: it was affected by a vector-push
ownership defect and is not comparable. Always run `verify` before publishing
measurements; use paired runs when attributing a change to a code revision.
