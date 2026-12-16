#include "runtime.h"

#include <stdint.h>

/* Minimal safety support uses PAL diagnostics and process termination. */

void rt_panic_loc(const char *msg, int64_t line, int64_t col, const char *file) {
    rt_runtime_write_panic_location(msg, line, col, file);
    // A build that unwinds lets the panic travel: the values the frames own
    // are released on the way out, and a catcher may take the panic back.
    // A build that aborts ends here, as it always did.
    if (rt_panic_unwinding()) {
        rt_unwind_run(msg);
    }
    exit(1);
}

int64_t rt_div_i64(int64_t a, int64_t b, int64_t line, int64_t col, const char *file) {
    if (b == 0) rt_panic_loc("division by zero", line, col, file);
    if (a == INT64_MIN && b == -1) rt_panic_loc("integer overflow in division", line, col, file);
    return a / b;
}

int64_t rt_rem_i64(int64_t a, int64_t b, int64_t line, int64_t col, const char *file) {
    if (b == 0) rt_panic_loc("division by zero", line, col, file);
    if (a == INT64_MIN && b == -1) rt_panic_loc("integer overflow in remainder", line, col, file);
    return a % b;
}

void rt_check_bounds_i64(int64_t index, int64_t len, int64_t line, int64_t col, const char *file) {
    if (index < 0 || index >= len) rt_panic_loc("index out of bounds", line, col, file);
}

void *rt_closure_env_alloc(int64_t size) {
    if (size <= 0) return NULL;
    return rt_malloc(size);
}
void rt_closure_env_free(void *env) { free(env); }

void rt_panic(const char *message) {
    rt_runtime_write_panic_message(message, 1);
    if (rt_panic_unwinding()) {
        rt_unwind_run(message);
    }
    exit(1);
}
