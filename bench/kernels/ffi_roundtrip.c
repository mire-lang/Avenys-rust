/* F1: FFI roundtrip.
 *
 * Calls a trivial C function 10M times. Measures the FFI call overhead.
 * Uses abs from libc as the callee. */
#include "_common.h"
#include <stdlib.h>

int main(void) {
    int64_t seed = SEED;
    for (int64_t i = 0; i < 10000000; i++) {
        seed = llabs(seed);
    }
    printf("%lld\n", (long long)seed);
    return 0;
}
