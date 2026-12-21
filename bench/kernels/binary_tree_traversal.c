/* B5: binary tree traversal.
 *
 * Builds a linked list of 1M nodes and traverses it. Measures
 * pointer-chasing overhead. */
#include "_common.h"
#include <stdlib.h>

int main(void) {
    int64_t seed = SEED;
    // Allocate nodes: each node is [value, next_ptr]
    int64_t *prev = NULL;
    int64_t *nodes = (int64_t *)malloc(1000000 * 2 * sizeof(int64_t));
    for (int64_t i = 0; i < 1000000; i++) {
        nodes[i * 2] = i;          // value
        nodes[i * 2 + 1] = (int64_t)(intptr_t)prev;  // next
        prev = &nodes[i * 2];
    }
    // Iterative traversal
    int64_t total = 0;
    int64_t *cur = prev;
    while (cur != NULL) {
        total += cur[0];
        cur = (int64_t *)(intptr_t)cur[1];
    }
    printf("%lld\n", (long long)total);
    free(nodes);
    return 0;
}
