/* A11: many small allocations.
 *
 * Allocates 1M small blocks (16-64 bytes) and frees them. Measures the
 * managed allocator's overhead vs raw malloc/free. */
#include "_common.h"
#include <stdlib.h>

int main(void) {
    int64_t seed = SEED;
    for (int64_t i = 0; i < 1000000; i++) {
        size_t sz = (size_t)((seed + i) % 48 + 16);
        void *p = malloc(sz);
        free(p);
        seed = (seed + (int64_t)sz) % 1000003;
    }
    printf("%lld\n", (long long)seed);
    return 0;
}
