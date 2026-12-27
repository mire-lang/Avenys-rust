#ifndef MIRE_RUNTIME_H
#define MIRE_RUNTIME_H

// Thread-local storage spelling. Included before anything that declares a
// MIRE_TLS local. See tls_compat.h for why this cannot be a plain keyword.
#include "tls_compat.h"

// Compatibilidad con Tiny C Compiler (tcc): tcc no soporta __int128.
// Cuando se compila con tcc, usamos long long (64-bit) como sustituto.
// Nota: esto limita el rango de i128/u128 a 64-bit en builds tcc, lo cual
// es aceptable para runtime y PAL (no se usan valores >64-bit allí).
#if defined(__TINYC__)
typedef long long i128_t;
typedef unsigned long long u128_t;
#else
typedef __int128 i128_t;
typedef unsigned __int128 u128_t;
#endif

// ═══════════════════════════════════════════════════════════════════════
//  Mire Runtime — public C API
//
//  This header declares all runtime functions available to compiled Mire
//  programs. Functions are grouped by module:
//
//    1. Managed memory   — heap-allocated strings with reference tracking
//    2. Strings          — string manipulation, case, search, split/join
//    3. Vecs             — dynamic arrays (vec[T])
//    4. Maps             — hash maps (map[K V])
//    5. Maybe[T]         — optional values (Some/None)
//    6. Result[T E]      — error handling (Ok/Err) + ? operator
//    7. Arr[T N]         — fixed-size arrays
//    8. Math             — trigonometry, statistics, range generation
//    9. Safety           — bounds checks, checked arithmetic, panics
//   10. I/O              — print, read line, arguments
//   11. Machine          — clocks, counters, the heap, the standard streams
//
// The platform layer — files, processes, sockets, the sandbox — is not here.
// It is written in Mire, in `mire::pal`, and calls the machine through libc.
// What this runtime offers is the language's own machinery, and the few
// machine primitives the compiler's built-ins lower to.
//
//  Backward-compat aliases:
//    rt_lists_* → rt_vecs_*   (lists.c renamed to vecs.c)
//    rt_dicts_* → rt_maps_*   (dicts.c renamed to maps.c)
//
//  Internal helpers (not part of the public ABI):
//    maps_internal.h — hash map internals
//    types.h         — MireResult struct, MIRE_KIND_* constants
// ═══════════════════════════════════════════════════════════════════════

#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#include <stdlib.h>

// ── The runtime's heap ─────────────────────────────────────────────────────
// The runtime owns its heap directly. A size of zero or less is not a
// request: it is the absence of one, and the answer is no memory. Keeping
// that rule in one place means every allocation in the runtime agrees on
// what an empty request means.
static inline void *rt_malloc(int64_t size) {
    if (size <= 0) return NULL;
    return malloc((size_t)size);
}

static inline void *rt_realloc(void *ptr, int64_t size) {
    if (size <= 0) return NULL;
    return realloc(ptr, (size_t)size);
}

// ── Cross-platform export macros ─────────────────────────────────────
// WASM: mark functions for JavaScript interop via wasm-ld
// Native: no-op (default visibility)
#if defined(__wasm__)
  #define MIRE_EXPORT __attribute__((visibility("default")))
  #define MIRE_WASM_EXPORT(name) __attribute__((export_name(name)))
#else
  #define MIRE_EXPORT
  #define MIRE_WASM_EXPORT(name)
#endif

// ═══════════════════════════════════════════════════════════════════════
//  1. Managed memory
//
//  Mire uses a bump-pointer arena allocator for all heap strings. Every
//  string returned by the runtime is managed unless noted otherwise.
//  Managed strings have a hidden header with length/capacity metadata
//  and a reference count. The arena is reserved at full size upfront
//  (1 GB through PAL virtual-memory reservation) to avoid pointer invalidation.
//  rt_managed_free() decrements refcount and returns string to free-list;
//  the entire arena is released at program exit via rt_managed_cleanup_all().
// ═══════════════════════════════════════════════════════════════════════

#define MIRE_STR_MANAGED     1  // allocated via managed allocator
#define MIRE_STR_UTF8_KNOWN  2  // utf8_cp field is valid
#define MIRE_STR_MAGIC 0x4D495245u  // the mark of a block of the allocator

typedef struct {
    size_t len;       // byte length (excluding NUL)
    size_t cap;       // allocated capacity (bytes)
    uint32_t flags;   // MIRE_STR_* flags
    uint32_t utf8_cp; // cached codepoint count (valid when MIRE_STR_UTF8_KNOWN set)
    int32_t refs;     // reference count (0 = unmanaged, >=1 = managed)
    uint32_t magic;   // MIRE_STR_MAGIC — only the allocator writes this word
    char data[];      // flexible array member — UTF-8 bytes + NUL
} MireManagedString;

char *rt_managed_alloc(size_t len);
char *rt_managed_from_slice(const char *src, size_t len);
char *rt_managed_from_cstr(const char *src);
char *rt_websocket_accept(const char *client_key);
char *rt_websocket_text_frame(const char *payload);
int64_t rt_web_log_append(const char *path, const char *line);
char *rt_managed_ensure_managed(char *ptr);
char *rt_managed_printf_i64(const char *fmt, long long value);
char *rt_managed_printf_f64(const char *fmt, double value);
void  rt_managed_free(char *value);           // decrements refcount, frees when 0
void  rt_managed_cleanup_all(void);           // releases the entire arena
void  rt_runtime_mark_threaded(void);         // stops the allocator skipping its lock
int   rt_managed_is_managed(const char *value);
size_t rt_managed_len(const char *value);
int   rt_managed_contains(const char *data_ptr);
void  rt_managed_register(char *data_ptr);    // no-op (ABI compat)
void  rt_managed_unregister(char *data_ptr);  // no-op (ABI compat)

// ── Memory statistics ────────────────────────────────────────────────────
// Returns total number of allocations since start.
int64_t rt_mem_alloc_count(void);
// Returns total bytes allocated since start.
int64_t rt_mem_alloc_bytes(void);
// Returns total number of deallocations since start.
int64_t rt_mem_free_count(void);
// Returns total bytes deallocated since start.
int64_t rt_mem_free_bytes(void);
// Returns current allocated bytes (live).
int64_t rt_mem_current_bytes(void);
// Returns peak allocated bytes at any point.
int64_t rt_mem_peak_bytes(void);
// Resets all memory counters to zero.
void rt_mem_reset_stats(void);
// Prints memory statistics to stdout (called via atexit on program exit).
void rt_print_mem_stats(void);
void  rt_managed_retain(char *data_ptr);      // increments refcount
int64_t rt_managed_try_append_owned(char *value, const char *suffix, size_t suffix_len);

// Raw strings use the PAL allocator and must be released with pal_free().
char *rt_strdup_raw(const char *src);
char *rt_strdup_raw_n(const char *src, size_t len);
char *rt_alloc_printf_raw_i64(const char *fmt, long long value);
size_t rt_string_growth_cap(size_t min_cap);
MireManagedString *rt_string_header(const char *data);

// ═══════════════════════════════════════════════════════════════════════
//  2. String operations
// ═══════════════════════════════════════════════════════════════════════

char *rt_string_copy(const char *value);
char *rt_string_concat(const char *left, const char *right);
char *rt_string_concat_literal_i64(const char *prefix, int64_t value);
char *rt_string_append_literal_i64_owned(char *value, const char *prefix, int64_t number);
char *rt_string_concat_n(size_t count, const char *const *parts);
// Fast memory copy: lower to LLVM memcpy intrinsic
void rt_memcpy_fast(void *dst, const void *src, int64_t size);
char *rt_strings_repeat(const char *input, int64_t count);
char *rt_string_append_owned(char *value, const char *suffix);
int64_t rt_strings_len(const char *s);
int64_t rt_string_to_i64(const char *value);
int64_t rt_f64_to_i64(double value);

// UTF-8 aware operations (work on codepoints, not bytes)
int64_t rt_strings_len_utf8(const char *s);
char   *rt_strings_substr_utf8(const char *input, int64_t start_cp, int64_t count_cp);
int64_t rt_strings_index_of_utf8(const char *s, const char *sub);

// Case conversion for the runtime's supported single-byte mappings. These
// helpers do not provide locale-sensitive or complete Unicode case folding.
char *rt_string_to_upper(const char *value);
char *rt_string_to_lower(const char *value);
char  rt_unicode_to_lower(unsigned char c);
char  rt_unicode_to_upper(unsigned char c);

// Number-to-string conversions
char *rt_i64_to_string(int64_t value);
char *rt_bool_to_string(int64_t value);
char *rt_f64_to_string(double value);
char *rt_f32_to_string(float value);

// The text of a number of floating point: the shortest text that reads back
// as the same number. The length of the text is the answer, and a negative
// length means the text does not fit in the buffer.
int rt_format_f64(char *buffer, size_t size, double value);
int rt_format_f32(char *buffer, size_t size, float value);
char *rt_i128_to_string(i128_t value);
char *rt_u128_to_string(u128_t value);

// Search, replace, trim, split, join
int64_t rt_strings_contains(const char *input, const char *needle);
char   *rt_strings_replace(const char *input, const char *from, const char *to);
char   *rt_strings_replace_first(const char *input, const char *from, const char *to);
int64_t rt_strings_starts_with(const char *str, const char *prefix);
int64_t rt_strings_ends_with(const char *str, const char *suffix);
char   *rt_strings_substr(const char *input, int64_t start, int64_t length);
char   *rt_strings_pad_left(const char *input, int64_t width, const char *pad);
char   *rt_strings_pad_right(const char *input, int64_t width, const char *pad);
char   *rt_strings_trim(const char *input);
char   *rt_strings_split_list(const char *input, const char *delimiter);
char   *rt_strings_join(char **parts, int64_t count, const char *delimiter);
int64_t rt_strings_index_of(const char *s, const char *sub);
int64_t rt_strings_index_of_from(const char *s, const char *sub, int64_t start);
int64_t rt_strings_char_at(const char *s, int64_t index);
char *rt_str_from_byte(int64_t byte_value);

// String module convenience aliases
char   *rt_strings_to_upper(const char *s);
char   *rt_strings_to_lower(const char *s);
char   *rt_strings_strip(const char *s);
void   *rt_strings_split(const char *s, const char *sep);
char   *rt_strings_join_list(void *parts, const char *sep);

// ═══════════════════════════════════════════════════════════════════════
//  3. Vecs — dynamic arrays (vec[T])
//
//  Internal layout: [capacity: i64, length: i64, elements...]
//  All functions return a (possibly reallocated) pointer.
// ═══════════════════════════════════════════════════════════════════════

void *rt_list_create(int64_t initial_cap, int64_t elem_size);
int64_t rt_list_len(void *list_ptr);
void *rt_list_push_i64(void *list_ptr, int64_t value);
void *rt_list_push_ptr(void *list_ptr, void *value);
/// Append a pointer the list takes over.
///
/// The value belongs to the list from here on: the list gives it back when it
/// dies. A value that somebody else owns is pushed with `rt_list_push_ptr`,
/// which counts a reference for the list.
void *rt_list_push_ptr_owned(void *list_ptr, void *value);
void *rt_list_push_scalar(void *list_ptr, int64_t value, int64_t elem_size);
int64_t rt_list_pop_i64(void *list_ptr);
void *rt_list_pop_ptr(void *list_ptr);
void *rt_list_concat(void *left_ptr, void *right_ptr);
void *rt_list_slice(void *list_ptr, int64_t start, int64_t end);
void *rt_list_remove(void *list_ptr, int64_t index);
void *rt_list_clear(void *list_ptr);
int64_t rt_list_get_i64(void *list_ptr, int64_t index);
void   rt_list_set_i64(void *list_ptr, int64_t index, int64_t value);
void *rt_list_get_ptr(void *list_ptr, int64_t index);
void  rt_list_free(void *list);
void *rt_lists_flatten(void *list);
void *rt_lists_sort(void *list);
int64_t rt_lists_contains_i64(void *list, int64_t needle);
int64_t rt_lists_index_of_i64(void *list, int64_t needle);
void *rt_lists_reverse(void *list);
void *rt_lists_unique(void *list);
int64_t rt_lists_first(void *list, int64_t line, int64_t col, const char *file);
int64_t rt_lists_last(void *list, int64_t line, int64_t col, const char *file);
char *rt_lists_join_list(void *list, const char *sep);

// Vecs module aliases (rt_vecs_*)
int64_t rt_vecs_len(void *vec);
void *rt_vecs_with_capacity_i64(int64_t capacity);
int64_t rt_vecs_get_i64(void *vec, int64_t index);
void   *rt_vecs_get_ptr(void *vec, int64_t index);
void   *rt_vecs_push_i64(void *vec, int64_t value);
/// Slow path of the inlined `vec::push` codegen: grow the vector by one
/// element and append `value`, returning the (possibly moved) list pointer.
/// Emitted as a real call because the capacity branch is taken once per
/// reallocation, not once per push.
void   *rt_vecs_grow_push_i64(void *vec, int64_t value);
void   *rt_vecs_push_ptr(void *vec, void *value);
void   *rt_vecs_push_str(void *vec, const char *value);
void   *rt_vecs_pop_ptr(void *vec);
/// Release a vector of strings.
///
/// The vector owns the strings it holds — `rt_vecs_push_str` copies the
/// string into the vector — so the release of the vector releases the copies
/// and then the block of the vector itself. A list does not know what its
/// elements are, so the owner of the vector says what they are: this is the
/// release of a `vec[str]`.
void    rt_vecs_free_strings(void *vec);
void    rt_vecs_set_i64(void *vec, int64_t index, int64_t value);
int64_t rt_vecs_pop(void *vec);
void   *rt_vecs_slice(void *vec, int64_t start, int64_t end);
void   *rt_vecs_concat(void *a, void *b);
void   *rt_vecs_remove(void *vec, int64_t index);
void   *rt_vecs_clear(void *vec);
void   *rt_vecs_flatten(void *vec);
void   *rt_vecs_sort(void *vec);
void   *rt_vecs_reverse(void *vec);
void   *rt_vecs_unique(void *vec);
int64_t rt_vecs_first(void *vec, int64_t line, int64_t col, const char *file);
int64_t rt_vecs_last(void *vec, int64_t line, int64_t col, const char *file);
int64_t rt_vecs_contains_i64(void *vec, int64_t needle);
int64_t rt_vecs_index_of_i64(void *vec, int64_t needle);
void   *rt_vecs_clone(void *vec);

// Lists module aliases (rt_lists_*) — backward compat
int64_t rt_lists_len(void *list);
int64_t rt_lists_get_i64(void *list, int64_t index);
void   *rt_lists_get_ptr(void *list, int64_t index);
char   *rt_vec_get_str(void *list, int64_t index);
int64_t rt_vec_len(void *list);
void   *rt_lists_push_i64(void *list, int64_t value);
void   *rt_lists_push_ptr(void *list, void *value);

// Process argv builder
char  **rt_build_argv(const char *cmd, void *args_vec, int64_t *argc_out);
void   rt_free_argv(char **argv, int64_t argc);

// ── The working directory the program started in ───────────────────────────
// The sandbox root is the directory the program was started in, so the
// runtime captures it before the user code runs. The value is borrowed: it
// belongs to the runtime.
void        rt_capture_startup_cwd(void);
const char *rt_startup_cwd(void);

// ── The command line the program was started with ─────────────────────────
// The generated entry point hands the runtime its argc/argv before the user
// code runs, so a program that asks for its arguments later gets the ones it
// was actually started with — not the ones of the process that loaded it, and
// not an empty list because /proc was not mounted.
void   rt_capture_startup_args(int32_t argc, char **argv);
int32_t rt_startup_argc(void);
char **rt_startup_argv(void);

//
// ── Raw buffer allocation ──────────────────────────────────────────
// Unmanaged malloc/free for opaque FFI buffers (SDL_Event, pixels, ...).
void   *rt_alloc_raw(int64_t size);
void    rt_free_raw(void *ptr);

// Address arithmetic on a raw buffer, in bytes; delta may be negative and a
// NULL base yields NULL. Needed because Mire's `+` on a ptr operand means
// string concatenation, so byte-at-a-time work has no spelling otherwise.
void   *rt_ptr_add(void *ptr, int64_t delta);

// ── Structs by value ────────────────────────────────────────────────
// A struct of numbers crosses the boundary by value: the struct of C and
// the struct of Mire have the same shape, so the compiler hands the fields
// over one by one instead of passing the address of the object.
typedef struct {
    int64_t first;
    int64_t second;
} rt_ffi_pair;

int64_t rt_ffi_pair_sum(rt_ffi_pair pair);

// ── Raw memory readers (little-endian) ──────────────────────────────
// Used by FFI bindings to decode C structs (SDL_Event, SDL_Rect, ...).
int64_t rt_read_u8(const void *ptr);
int64_t rt_read_u16(const void *ptr);
int64_t rt_read_u32(const void *ptr);
void    rt_blend_u32(void *ptr, int64_t color, int64_t alpha);
int64_t rt_read_i32(const void *ptr);
int64_t rt_read_u64(const void *ptr);
 int64_t rt_read_ptr(const void *ptr);
double  rt_read_f64(const void *ptr);
double  rt_read_f32(const void *ptr);

// ── C-string → managed string ────────────────────────────────────────
// Reads a null-terminated C string at `ptr` and returns a managed copy.
// Used by FFI bindings to decode `const char *` fields inside C structs
// (e.g. SDL_TextInputEvent.text in SDL3).
char   *rt_read_cstr(const void *ptr);

// ── 5x7 bitmap font (public domain, standard font5x7) ────────────────
// Returns 1 if pixel (col, row) of character `ch` is lit. Accepts ASCII
// 32..126, Latin-1 Spanish (0xA1..0xFF with accent overlays), and '?' for
// anything else. col: 0..4, row: 0..6 (bit 0 = top).
int64_t rt_font_get_pixel(int64_t ch, int64_t col, int64_t row);
// Decode the UTF-8 codepoint at byte offset i; returns the codepoint.
int64_t rt_font_char_at(const char *s, int64_t i);
// Byte-length (1..4) of the UTF-8 sequence starting at byte offset i.
int64_t rt_font_char_len(const char *s, int64_t i);

// ── Raw memory writers (little-endian) ──────────────────────────────
// Used by FFI bindings to encode C structs before passing to C.
void rt_write_u8(void *ptr, int64_t value);
void rt_write_u16(void *ptr, int64_t value);
void rt_write_u32(void *ptr, int64_t value);
void rt_write_i32(void *ptr, int64_t value);
void rt_write_f32(void *ptr, double value);
void rt_write_f64(void *ptr, double value);
void rt_write_u64(void *ptr, int64_t value);

int64_t rt_lists_pop(void *list);
void   *rt_lists_slice(void *list, int64_t start, int64_t end);
void   *rt_lists_concat(void *a, void *b);
void   *rt_lists_remove(void *list, int64_t index);
void   *rt_lists_clear(void *list);

// ═══════════════════════════════════════════════════════════════════════
//  4. Maps — hash maps (map[K V])
//
//  Implementation split:
//    maps_internal.c — hashing, slot access, bucket management
//    maps.c          — public API (get/set/has/remove/to_string)
//
//  Key/value kinds:
//    MIRE_KIND_SCALAR=1  MIRE_KIND_BOOL=2   MIRE_KIND_STR=3
//    MIRE_KIND_MAP=4     MIRE_KIND_PTR=5
// ═══════════════════════════════════════════════════════════════════════

enum {
    MIRE_KIND_SCALAR = 1,
    MIRE_KIND_BOOL = 2,
    MIRE_KIND_STR = 3,
    MIRE_KIND_MAP = 4,
    MIRE_KIND_PTR = 5,
};

typedef struct MireDictEntry {
    int64_t hash;
    int64_t next;
    int64_t key_i64;
} MireDictEntry;

typedef struct {
    int64_t len;
    int64_t cap;
    int64_t key_kind;
    int64_t value_kind;
    int64_t key_size;
    int64_t value_size;
    int64_t bucket_cap;
    int64_t *buckets;
    MireDictEntry *entries;
    uint8_t *key_storage;
    uint8_t *value_storage;
} MireDict;

int64_t rt_dict_len(void *dict_ptr);
void *rt_dict_ensure(void *dict_ptr);
void *rt_dict_ensure_kind(void *dict_ptr, int64_t key_kind, int64_t value_kind);
int64_t rt_dict_get_i64(void *dict_ptr, int64_t key_kind, int64_t key_i64,
                         void *key_ptr, int64_t default_value);
void  *rt_dict_set_i64(void *dict_ptr, int64_t key_kind, int64_t value_kind,
                         int64_t key_i64, void *key_ptr, int64_t value);
void  *rt_dict_get_ptr(void *dict_ptr, int64_t key_kind, int64_t key_i64,
                         void *key_ptr, void *default_value);
void  *rt_dict_set_ptr(void *dict_ptr, int64_t key_kind, int64_t value_kind,
                         int64_t key_i64, void *key_ptr, void *value);
int64_t rt_dict_has(void *dict_ptr, int64_t key_kind, int64_t key_i64, void *key_ptr);
void  *rt_dict_remove(void *dict_ptr, int64_t key_kind, int64_t key_i64, void *key_ptr);
char  *rt_dict_to_string(void *dict_ptr);
void   rt_dict_free(void *dict_ptr);
void  *rt_dict_keys(void *dict_ptr);
void  *rt_dict_values(void *dict_ptr);

// Dicts module aliases (rt_dicts_*) — backward compat
int64_t rt_dicts_len(void *dict);
void   *rt_dicts_get(void *dict, const char *key);
int64_t rt_dicts_get_i64(void *dict, const char *key);
void   *rt_dicts_set(void *dict, const char *key, void *value);
void   *rt_dicts_set_i64(void *dict, const char *key, int64_t value);
int64_t rt_dicts_has(void *dict, const char *key);
void   *rt_dicts_remove(void *dict, const char *key);
void   *rt_dicts_keys(void *dict);
void   *rt_dicts_values(void *dict);
int64_t rt_dicts_entries(void *dict);
void   *rt_dicts_merge(void *a, void *b);
int64_t rt_dicts_is_empty(void *dict);
void   *rt_dicts_set_with_kind(void *dict, const char *key, void *value, int64_t value_kind);

// Maps module aliases (rt_maps_*)
int64_t rt_maps_len(void *map);
void   *rt_maps_get(void *map, const char *key);
int64_t rt_maps_get_i64(void *map, const char *key);
int64_t rt_maps_get_i64_fast(void *map, const char *key);
int64_t rt_maps_get_i64_literal(void *map, const char *prefix, int64_t value);
void   *rt_maps_set(void *map, const char *key, void *value);
void   *rt_maps_set_i64(void *map, const char *key, int64_t value);
void   *rt_maps_set_with_kind(void *map, const char *key, void *value, int64_t value_kind);
int64_t rt_maps_has(void *map, const char *key);
void   *rt_maps_remove(void *map, const char *key);
void   *rt_maps_keys(void *map);
void   *rt_maps_values(void *map);
int64_t rt_maps_entries(void *map);
void   *rt_maps_merge(void *a, void *b);
int64_t rt_maps_is_empty(void *map);

// ═══════════════════════════════════════════════════════════════════════
//  5. Maybe[T] — optional values
//
//  Representation: NULL = None, non-NULL = heap pointer to value.
//  Unwrap functions panic with location info on None.
//  Unwrap_or functions return the default on None (no panic).
// ═══════════════════════════════════════════════════════════════════════

void *rt_maybe_some_i64(int64_t value);
void *rt_maybe_some_str(char *value);
void *rt_maybe_some_f64(double value);
void *rt_maybe_some_ptr(void *value);
int64_t rt_maybe_is_none(void *ptr);
int64_t rt_maybe_is_some(void *ptr);
void   *rt_maybe_none_as_ptr(void);
int64_t rt_maybe_unwrap_i64(void *ptr, int64_t line, int64_t col, const char *file);
char   *rt_maybe_unwrap_str(void *ptr, int64_t line, int64_t col, const char *file);
double  rt_maybe_unwrap_f64(void *ptr, int64_t line, int64_t col, const char *file);
void   *rt_maybe_unwrap_ptr(void *ptr, int64_t line, int64_t col, const char *file);
int64_t rt_maybe_unwrap_or_i64(void *ptr, int64_t default_val);
char   *rt_maybe_unwrap_or_str(void *ptr, char *default_val);
double  rt_maybe_unwrap_or_f64(void *ptr, double default_val);
void   *rt_maybe_unwrap_or_ptr(void *ptr, void *default_val);
void    rt_maybe_free(void *ptr);

// ═══════════════════════════════════════════════════════════════════════
//  6. Result[T E] — error handling
//
//  Representation: heap-allocated MireResult { tag, payload }.
//  tag=1 → Ok, tag=0 → Err.
//  The ? operator calls rt_result_is_err/rt_maybe_is_none to check,
//  then either propagates (early return) or unwraps.
// ═══════════════════════════════════════════════════════════════════════

void *rt_result_ok_i64(int64_t value);
void *rt_result_ok_str(char *value);
void *rt_result_ok_ptr(void *value);
void *rt_result_err_i64(int64_t error);
void *rt_result_err_str(char *error);
void *rt_result_err_ptr(void *error);
int64_t rt_result_is_ok(void *ptr);
int64_t rt_result_is_err(void *ptr);
void   *rt_result_err_payload(void *ptr);
int64_t rt_result_unwrap_i64(void *ptr, int64_t line, int64_t col, const char *file);
char   *rt_result_unwrap_str(void *ptr, int64_t line, int64_t col, const char *file);
double  rt_result_unwrap_f64(void *ptr, int64_t line, int64_t col, const char *file);
void   *rt_result_unwrap_ptr(void *ptr, int64_t line, int64_t col, const char *file);
char   *rt_result_unwrap_err_str(void *ptr, int64_t line, int64_t col, const char *file);
int64_t rt_result_unwrap_or_i64(void *ptr, int64_t default_val);
char   *rt_result_unwrap_or_str(void *ptr, char *default_val);
double  rt_result_unwrap_or_f64(void *ptr, double default_val);
void   *rt_result_unwrap_or_ptr(void *ptr, void *default_val);
void    rt_result_free(void *ptr);

// ═══════════════════════════════════════════════════════════════════════
//  7. Arr[T N] — fixed-size arrays
//
//  Pointer to N contiguous elements. Count is passed explicitly.
//  No allocation needed; points to stack or static memory.
// ═══════════════════════════════════════════════════════════════════════

int64_t rt_arr_len(void *arr, int64_t count);
int64_t rt_arr_first_i64(void *arr, int64_t count, int64_t line, int64_t col, const char *file);
int64_t rt_arr_last_i64(void *arr, int64_t count, int64_t line, int64_t col, const char *file);
int64_t rt_arr_contains_i64(void *arr, int64_t count, int64_t needle);
int64_t rt_arr_index_of_i64(void *arr, int64_t count, int64_t needle);
void   rt_arr_reverse_i64(void *arr, int64_t count);
char   *rt_arr_join(void *arr, int64_t count, const char *sep);

// ═══════════════════════════════════════════════════════════════════════
//  8. Math operations
//
//  The arithmetic the language can express is in Mire now: the square
//  root, the power, the exponential, the logarithm, the integer arithmetic
//  and the reductions over a list of numbers live in `mire::runtime`.
//  What is declared here is the part the language has no expression for,
//  plus the rounding the compiler's builtins reach.
// ═══════════════════════════════════════════════════════════════════════

double  rt_math_pi(void);
double  rt_math_e(void);
double  rt_math_tau(void);
double  rt_math_sin(double value);
double  rt_math_cos(double value);
double  rt_math_tan(double value);
double  rt_math_atan2(double y, double x);
double  rt_math_asin(double value);
double  rt_math_acos(double value);
double  rt_math_sqrt(double value);
// Compatibility entries: mire-lib 2.1.0-beta still names these two from
// `mire::aux::pal`, so they stay even though `mire::runtime::math` has the
// Mire implementations.
double  rt_math_pow(double base, double exponent);
double  rt_math_fabs(double value);
int64_t rt_math_round(double value);
int64_t rt_math_floor(double value);
int64_t rt_math_ceil(double value);
void   *rt_math_range_i64(int64_t end);
void   *rt_math_range_between_i64(int64_t start, int64_t end);
void   *rt_math_range_step_i64(int64_t start, int64_t end, int64_t step);

// Simple leaf functions for call_overhead benchmark
int64_t rt_math_leaf_add(int64_t a, int64_t b);
int64_t rt_math_leaf_mul(int64_t a, int64_t b);

// Pseudo-random number generation (xorshift* PRNG)
void rt_math_random_seed(int64_t seed);
int64_t rt_math_random_u64(void);
int64_t rt_math_random_i64(void);
double  rt_math_random_f64(void);
int64_t rt_math_random_bool(void);
int64_t rt_math_random_range_i64(int64_t min, int64_t max);

// Constants
double  rt_math_inf(void);
double  rt_math_neg_inf(void);
double  rt_math_nan(void);
double  rt_math_epsilon(void);

// Float manipulation
double  rt_math_fmod(double x, double y);
double  rt_math_remainder(double x, double y);
double  rt_math_trunc(double value);
double  rt_math_fma(double x, double y, double z);
double  rt_math_copysign(double x, double y);
double  rt_math_frexp(double value, int *exponent);
double  rt_math_ldexp(double value, int i);
double  rt_math_nextafter(double x, double y);
double  rt_math_ulp(double value);
double  rt_math_modf(double value, double *iptr);

// Float classification
int64_t rt_math_isfinite(double value);
int64_t rt_math_isinf(double value);
int64_t rt_math_isnan(double value);
int64_t rt_math_isclose(double a, double b, double rel_tol, double abs_tol);

// Power, exponential and logarithmic
double  rt_math_cbrt(double value);
double  rt_math_exp2(double value);
double  rt_math_expm1(double value);
double  rt_math_log2(double value);
double  rt_math_log1p(double value);

// Trigonometric (additional)
double  rt_math_atan(double value);

// Angular conversion
double  rt_math_degrees(double value);
double  rt_math_radians(double value);

// Hyperbolic
double  rt_math_sinh(double value);
double  rt_math_cosh(double value);
double  rt_math_tanh(double value);
double  rt_math_asinh(double value);
double  rt_math_acosh(double value);
double  rt_math_atanh(double value);

// Special functions
double  rt_math_erf(double value);
double  rt_math_erfc(double value);
double  rt_math_gamma(double value);
double  rt_math_lgamma(double value);

// Summation and product
double  rt_math_fsum(void *list);
double  rt_math_prod(void *list, double start);
double  rt_math_sumprod(void *p, void *q);
double  rt_math_dist(void *p, void *q);
double  rt_math_hypot(double x, double y);

// ═══════════════════════════════════════════════════════════════════════
//  9. Safety — panics, checked arithmetic, bounds checking
//
//  All functions that can fail receive (line, col, file) for
//  error reporting with source location.
// ═══════════════════════════════════════════════════════════════════════

void rt_panic(const char *message);
void rt_panic_loc(const char *msg, int64_t line, int64_t col, const char *file);
int64_t rt_div_i64(int64_t a, int64_t b, int64_t line, int64_t col, const char *file);
int64_t rt_rem_i64(int64_t a, int64_t b, int64_t line, int64_t col, const char *file);
void rt_check_bounds_i64(int64_t index, int64_t len, int64_t line, int64_t col, const char *file);
void *rt_closure_env_alloc(int64_t size);
void  rt_closure_env_free(void *env);

// ── The unwinding ─────────────────────────────────────────────────────
//
// A build that aborts on a panic uses none of this. A build that unwinds
// registers every scope that owns values, so a panic releases them on the
// way out, and a catcher may take the panic back instead of the process
// ending.
//
// The strategy is what the entry point tells the runtime when the program
// starts: 0 = abort, 1 = unwind.
void   rt_set_panic_strategy(int64_t unwind);
int64_t rt_panic_unwinding(void);

// The frames of the scopes that own values. `cleanup` releases what the
// scope holds; `ctx` is the table of slots those values live in.
void   rt_unwind_push(void (*cleanup)(void *), void *ctx);
void   rt_unwind_pop(void);
void   rt_unwind_pop_n(int64_t count);
int64_t rt_unwind_depth_now(void);

// Run the cleanups of the frames above the catcher and hand the panic to it.
// The answer is 1 when a catcher took the panic, and 0 when there was none.
int64_t rt_unwind_run(const char *message);

// The catcher. `rt_catch_begin` opens one and answers the buffer the program
// hands to `setjmp`: the jump comes back to the frame that called it, so the
// `setjmp` has to happen there and not in the runtime. `rt_catch_state`
// answers whether a panic came back: the value the `setjmp` answers is
// undefined once the jump has come back, so the program asks the runtime
// instead. `rt_catch_end` closes the catcher that is open and answers the
// message of the panic, or null when there was none.
void       *rt_catch_begin(void);
int64_t     rt_catch_state(void);
const char *rt_catch_end(int64_t caught);
void        rt_catch_close_top(void);

// The message of the panic being unwound.
void        rt_panic_set_message(const char *message);
const char *rt_panic_message(void);

// ═══════════════════════════════════════════════════════════════════════
//  10. I/O helpers
// ═══════════════════════════════════════════════════════════════════════

void   *dasu(int64_t value);
char   *ireru(const char *prompt);

// Standard streams. `selector` is 1 for stdout and 2 for stderr; anything else
// clamps to stdout. Runtime writes go straight to the descriptor and are not
// buffered by libc.
int64_t rt_io_write(int64_t selector, const char *data);
int64_t rt_io_write_n(int64_t selector, const char *data, int64_t count);
int64_t rt_io_write_line(int64_t selector, const char *data);
int64_t rt_io_write_i64(int64_t selector, int64_t value, int64_t newline);
int64_t rt_io_write_f64(int64_t selector, double value, int64_t newline);
int64_t rt_io_flush(int64_t selector);
int64_t rt_io_error(int64_t selector);
int64_t rt_io_clear(int64_t selector);
int64_t rt_io_fd(int64_t selector);
int64_t rt_io_read_char(void);
char   *rt_io_read_line(void);
char   *rt_io_read_bytes(int64_t count);
char   *rt_io_read_all(void);
int64_t rt_io_available(void);
int64_t rt_io_wait(int64_t timeout_ms);
int64_t rt_io_is_tty(void);

// ── The standard streams, at the descriptor level ───────────────────────────
// The runtime writes to the standard streams without libc's buffering, so a
// line that was written is on the terminal before the program does anything
// else. The error flags are per thread.
int64_t rt_stream_write(int64_t selector, const void *buffer, int64_t length);
int64_t rt_stream_error(int64_t selector);
int64_t rt_stream_clear_error(int64_t selector);
int64_t rt_stream_read(void *buffer, int64_t capacity);
int64_t rt_stream_available(void);
int64_t rt_stream_wait(int64_t timeout_ms);
int64_t rt_stream_is_tty(void);
void rt_runtime_write_panic_location(const char *message, int64_t line,
                                     int64_t column, const char *file);
void rt_runtime_write_panic_message(const char *message, int use_unknown_fallback);
void   *rt_get_args(int argc, char **argv);
// The arguments of the program itself, from the capture the entry point made.
// Returns an empty list when the program was started without a runtime (a
// freestanding build) or before the capture happened.
void   *rt_process_args(void);
char   *rt_time_elapsed_ms_str(int64_t start_ns);
// start_ms must come from rt_cpu_time_ms().
char   *rt_cpu_elapsed_ms_str(int64_t start_ms);

// ═══════════════════════════════════════════════════════════════════════
//  11. The machine
//
//  The primitives the compiler's built-ins lower to. They are the runtime's
//  own answer to "what does the machine say", asked through libc and
//  nothing else. The platform layer in `mire::pal` offers the richer
//  versions of the same questions.
// ═══════════════════════════════════════════════════════════════════════

// The wall clock, in milliseconds and in nanoseconds since the epoch.
int64_t rt_time_now_ms(void);
int64_t rt_time_now_ns(void);
// The monotonic clock, in nanoseconds. Never goes backwards.
int64_t rt_time_monotonic_ns(void);
// The processor time this process has used, in milliseconds.
int64_t rt_cpu_time_ms(void);
// The number of processors the machine has.
int64_t rt_cpu_count(void);
// The memory of the machine, in bytes: all of it, what is free, and what
// this process is using.
int64_t rt_mem_total(void);
int64_t rt_mem_available(void);
int64_t rt_mem_process(void);
// Fill a buffer with random bytes. False when the machine has no entropy.
bool rt_random_fill(void *buffer, int64_t length);
// The runtime's heap, for the built-ins that ask for memory directly.
void *rt_alloc(int64_t size);
void  rt_free(void *ptr);
// ── Box allocator statistics ───────────────────────────────────────────────
// A box of the language lives on the runtime heap: `own::(x) :T` allocates
// there and the release of the box frees there. The counts are what let a
// test see a box leave the heap — a box that is released once is released
// once, not twice and not never.
int64_t rt_box_alloc_count(void);
int64_t rt_box_free_count(void);
int64_t rt_box_live_count(void);

// ═══════════════════════════════════════════════════════════════════════
//  11. Byte / text helpers
//
//  The digests, the encodings and the signatures are not here: they are in
//  `mire::pal`, written in Mire, and they call the machine through libc.
//  What stays is the one primitive that has no library spelling — reading
//  the byte at an offset of a string.
// ═══════════════════════════════════════════════════════════════════════

int64_t rt_crypto_byte_at(const char *s, int64_t i);

// ═══════════════════════════════════════════════════════════════════════
//   12. Thread operations
// ═══════════════════════════════════════════════════════════════════════

int64_t rt_thread_spawn_closure(void *fn_ptr, void *env_ptr);
// Wait for a thread to end. The value it returned is written to
// `ret_storage` when there is somewhere to write it.
int64_t rt_thread_join(int64_t tid, void *ret_storage);

// ═══════════════════════════════════════════════════════════════════════
//   13. Atomic cells
//
//  A cell is a lock and a payload. The lock is what makes a read of the cell
//  and a write of it indivisible, so two threads cannot see half of a write.
//  The cell is a handle: the address never changes, so a cell can be handed
//  to a thread without copying the payload. The cell is shared, so it counts
//  its holders and frees itself when the last one lets go of it.
// ═══════════════════════════════════════════════════════════════════════

void *rt_atomic_new_i64(int64_t value);
void *rt_atomic_new_f64(double value);
int64_t rt_atomic_load_i64(void *cell);
double rt_atomic_load_f64(void *cell);
void rt_atomic_store_i64(void *cell, int64_t value);
void rt_atomic_store_f64(void *cell, double value);
void rt_atomic_retain(void *cell);
void rt_atomic_release(void *cell);

#endif // MIRE_RUNTIME_H
