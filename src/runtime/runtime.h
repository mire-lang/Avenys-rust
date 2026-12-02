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
//   11. PAL (platform)   — filesystem, networking, process, threads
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

typedef struct {
    size_t len;       // byte length (excluding NUL)
    size_t cap;       // allocated capacity (bytes)
    uint32_t flags;   // MIRE_STR_* flags
    uint32_t utf8_cp; // cached codepoint count (valid when MIRE_STR_UTF8_KNOWN set)
    int32_t refs;     // reference count (0 = unmanaged, >=1 = managed)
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

// Process shell capture — runs a command and returns output as managed string.
char   *rt_proc_capture_output(const char *cmd);

// Safe argv-based process execution with output capture (no shell).
char   *rt_proc_capture_argv(const char *cmd, void *args_vec);

// Extended argv-based capture (no shell): optional working directory
// ("" = inherit current), optional stderr merge (merge_err != 0 dup2's stderr
// onto the capture pipe). The child's exit code is stored in a thread-local
// slot readable via rt_proc_last_exit (127 = spawn failure, 126 = bad cwd).
char   *rt_proc_capture_argv2(const char *cmd, void *args_vec,
                              const char *cwd, int64_t merge_err);
int64_t rt_proc_last_exit(void);

// Asynchronous argv-based process (no shell). The child runs in the background
// while the program keeps serving its own work: a language server cannot stop
// answering requests while a compiler runs.
//
//   rt_proc_start_argv2 -> job handle (0 on failure)
//   rt_proc_poll        -> 1 finished, 0 running, -1 unknown handle
//   rt_proc_take        -> captured output; the exit code is left in the
//                          thread-local slot read by rt_proc_last_exit
//   rt_proc_cancel      -> stop a running child and release the job
int64_t rt_proc_start_argv2(const char *cmd, void *args_vec,
                            const char *cwd, int64_t merge_err);
int64_t rt_proc_poll(int64_t id);
char   *rt_proc_take(int64_t id);
void    rt_proc_cancel(int64_t id);

// Read a single line from the controlling terminal (/dev/tty) without a shell.
// Returns "y" when no controlling terminal is available (non-interactive), so
// callers can default a Y/n prompt exactly like the old `read ... || echo y`.
char   *rt_read_tty(void);

// Read an entire file as a runtime-managed string.
char   *rt_fs_read_bytes(const char *path);

// ── PAL handle bridges ──
// Scalar FFI adapters for PAL socket handles. Mire represents opaque handles
// as i64; these bridges preserve the PAL's typed, generation-checked ABI.
int64_t rt_pal_socket_connect(const char *host, uint16_t port, int32_t flags);
int64_t rt_pal_listener_bind(uint16_t port, int32_t flags);
int64_t rt_pal_unix_connect(const char *path, int32_t flags);
int64_t rt_pal_unix_bind(const char *path, int32_t flags);
int64_t rt_pal_listener_accept(int64_t listener);
int64_t rt_pal_socket_send(int64_t socket, const char *data, int64_t length);
int64_t rt_pal_socket_recv(int64_t socket, char *buffer, int64_t capacity);
int64_t rt_pal_listener_send(int64_t listener, const char *data, int64_t length);
int64_t rt_pal_listener_recv(int64_t listener, char *buffer, int64_t capacity);
void rt_pal_socket_close(int64_t socket);
void rt_pal_listener_close(int64_t listener);

// ── The working directory the program started in ───────────────────────────
// The sandbox root is the directory the program was started in, so the
// runtime captures it before the user code runs. The value is borrowed: it
// belongs to the runtime.
void        rt_capture_startup_cwd(void);
const char *rt_startup_cwd(void);

// ── Sandbox policy bridges ──
// The `pal_sbx_*` accessors are [BORROWED]; these `rt_` wrappers exist so they
// cross into Mire without the compiler treating them as owned buffers. See the
// long explanation in helpers.c. All three return borrowed storage.
const char *rt_sbx_get_root(void);
const char *rt_sbx_reason_text(void);
const char *rt_sbx_detail(void);
void        rt_sbx_init(void);

// Authorise a second writable subtree (~/.owl for the package store) in addition
// to the project root. A tool that manages its own store calls this once at
// startup; every other program never gets the capability. Passing NULL revokes.
void        rt_sbx_set_tool_home(const char *path);
const char *rt_sbx_get_tool_home(void);

// Environment access. The bridge has a name of its own because the PAL symbol
// `pal_env_get` is also declared by other packages with a different Mire type;
// one type per symbol name means the two declarations would disagree. The
// value is borrowed from the process environment.
const char *rt_env_get(const char *name);
const char *rt_env_cwd(void);

// Runtime-gated shell. Returns borrowed thread-local storage (empty on denial
// or failure — check last_error); the exit status is separate.
const char *rt_proc_shell(const char *command);
int64_t     rt_proc_shell_status(void);

// Safe channel receive into a caller-owned buffer (no PAL bytes handoff).
int64_t rt_channel_recv_into(int64_t ch_handle, char *buf, int64_t capacity);

//
// ── Raw buffer allocation ──────────────────────────────────────────
// Unmanaged malloc/free for opaque FFI buffers (SDL_Event, pixels, ...).
void   *rt_alloc_raw(int64_t size);
void    rt_free_raw(void *ptr);

// Address arithmetic on a raw buffer, in bytes; delta may be negative and a
// NULL base yields NULL. Needed because Mire's `+` on a ptr operand means
// string concatenation, so byte-at-a-time work has no spelling otherwise.
void   *rt_ptr_add(void *ptr, int64_t delta);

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

// ═══════════════════════════════════════════════════════════════════════
//  10. I/O helpers
// ═══════════════════════════════════════════════════════════════════════

void   *dasu(int64_t value);
char   *ireru(const char *prompt);

// Standard streams. `selector` is 1 for stdout and 2 for stderr; anything else
// clamps to stdout. Runtime writes use the PAL and are not buffered by libc.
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
void rt_runtime_write_panic_location(const char *message, int64_t line,
                                     int64_t column, const char *file);
void rt_runtime_write_panic_message(const char *message, int use_unknown_fallback);
void   *rt_get_args(int argc, char **argv);
char   *rt_time_elapsed_ms_str(int64_t start_ns);
// start_ms must come from pal_cpu_time_ms().
char   *rt_cpu_elapsed_ms_str(int64_t start_ms);

// ═══════════════════════════════════════════════════════════════════════
//  11. Byte / file utilities (used by kioto)
// ═══════════════════════════════════════════════════════════════════════

int64_t rt_crypto_byte_at(const char *s, int64_t i);
char   *rt_crypto_sha256_hex(const char *s);
char   *rt_crypto_sha512_hex(const char *s);
char   *rt_crypto_sha256_file_hex(const char *path);
char   *rt_crypto_sha512_file_hex(const char *path);
char   *rt_crypto_base64_file(const char *path);
bool    rt_crypto_ed25519_verify_b64(const char *pubkey_b64, const char *data_file,
                                     const char *sig_b64);
bool    rt_crypto_ed25519_verify_file(const char *pubkey_b64, const char *data_file,
                                      const char *sig_file);
char   *rt_crypto_ed25519_pubkey_raw_b64(const char *pem_path);
char   *rt_read_bytes(const char *path);
int     rt_hex_to_file(const char *path, const char *hex);

// ═══════════════════════════════════════════════════════════════════════
//   12. Thread operations
// ═══════════════════════════════════════════════════════════════════════

int64_t rt_thread_spawn_closure(void *fn_ptr, void *env_ptr);

#endif // MIRE_RUNTIME_H
