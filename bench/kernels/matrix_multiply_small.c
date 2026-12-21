/* B6: matrix multiply small.
 *
 * Multiplies 100x100 matrices, 1000 iterations. Measures cache locality
 * and nested loop performance. */
#include "_common.h"
#include <stdlib.h>

int main(void) {
    int64_t seed = SEED;
    const int n = 100;
    int64_t *a = (int64_t *)malloc(n * n * sizeof(int64_t));
    int64_t *b = (int64_t *)malloc(n * n * sizeof(int64_t));
    int64_t *c = (int64_t *)calloc(n * n, sizeof(int64_t));
    for (int i = 0; i < n; i++) {
        for (int j = 0; j < n; j++) {
            a[i * n + j] = (i + j) % 97;
            b[i * n + j] = (i * 2 + j) % 97;
        }
    }
    for (int iter = 0; iter < 1000; iter++) {
        for (int i = 0; i < n; i++) {
            for (int j = 0; j < n; j++) {
                int64_t sum = 0;
                for (int k = 0; k < n; k++) {
                    sum += a[i * n + k] * b[k * n + j];
                }
                c[i * n + j] = sum;
            }
        }
    }
    int64_t acc = 0;
    for (int i = 0; i < n; i++) {
        for (int j = 0; j < n; j++) {
            acc = (acc + c[i * n + j]) % 1000003;
        }
    }
    printf("%lld\n", (long long)acc);
    free(a);
    free(b);
    free(c);
    return 0;
}
