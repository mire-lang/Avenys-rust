/* C3: string build large.
 *
 * Builds a string of ~100KB by progressive addition. Measures buffer
 * growth and copy cost on the string path. */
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
    char *s = (char *)malloc(1);
    s[0] = '\0';
    char buf[32];
    for (int64_t i = 0; i < 100000; i++) {
        int n = snprintf(buf, sizeof(buf), "x%lld", (long long)(i % 10));
        s = str_concat_free(s, buf);
    }
    seed = (seed + (int64_t)strlen(s)) % 1000003;
    printf("%lld\n", (long long)seed);
    free(s);
    return 0;
}
