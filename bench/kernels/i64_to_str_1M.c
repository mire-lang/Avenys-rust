/* A10: integer-to-text round trip, 1M iterations.
 *
 * Converts 1M integers to strings and parses them back. Measures the
 * i64<->str conversion path. */
#include "_common.h"
#include <stdio.h>

int main(void) {
    int64_t seed = SEED;
    char buf[32];
    for (int64_t i = 0; i < 1000000; i++) {
        int64_t n = (seed + i) % 1000000;
        int len = snprintf(buf, sizeof(buf), "%lld", (long long)n);
        int64_t back = 0;
        sscanf(buf, "%lld", (long long *)&back);
        seed = (seed + back + (int64_t)len) % 1000003;
    }
    printf("%lld\n", (long long)seed);
    return 0;
}
