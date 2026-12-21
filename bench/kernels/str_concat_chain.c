/* C2: string concat chain.
 *
 * Concatenates 10 short strings in a chain, 1M iterations. Measures
 * malloc/realloc overhead and string concat cost. */
#include "_common.h"
#include <string.h>

char *str_concat_free(char *a, const char *b) {
    size_t alen = a ? strlen(a) : 0;
    size_t blen = strlen(b);
    char *r = (char *)realloc(a, alen + blen + 1);
    if (!r) return NULL;
    memcpy(r + alen, b, blen + 1);
    return r;
}

int main(void) {
    int64_t seed = SEED;
    for (int64_t i = 0; i < 1000000; i++) {
        char *s = (char *)malloc(1);
        s[0] = '\0';
        for (int64_t j = 0; j < 10; j++) {
            char buf[32];
            int n = snprintf(buf, sizeof(buf), "part%lld", (long long)j);
            s = str_concat_free(s, buf);
        }
        seed = (seed + (int64_t)strlen(s)) % 1000003;
        free(s);
    }
    printf("%lld\n", (long long)seed);
    return 0;
}
