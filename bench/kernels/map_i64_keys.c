/* M11: map with integer keys.
 *
 * The C leg uses an open-addressed map with scalar i64 keys, so the lookup
 * does not pay for string formatting or hashing.
 */
#include "_common.h"

typedef struct { int64_t key; int64_t value; int occ; } slot_t;
typedef struct { slot_t *s; size_t cap; size_t len; } map_t;

static uint64_t mix64(uint64_t x) {
    x ^= x >> 33;
    x *= 0xff51afd7ed558ccdULL;
    x ^= x >> 33;
    x *= 0xc4ceb9fe1a85ec53ULL;
    x ^= x >> 33;
    return x;
}

static void map_grow(map_t *m) {
    size_t ncap = m->cap * 2;
    slot_t *ns = (slot_t *)calloc(ncap, sizeof(slot_t));
    for (size_t i = 0; i < m->cap; i++) {
        if (!m->s[i].occ) continue;
        size_t idx = (size_t)(mix64((uint64_t)m->s[i].key) % ncap);
        while (ns[idx].occ) idx = (idx + 1) % ncap;
        ns[idx] = m->s[i];
    }
    free(m->s);
    m->s = ns;
    m->cap = ncap;
}

static void map_set(map_t *m, int64_t key, int64_t value) {
    if (m->len * 4 >= m->cap * 3) map_grow(m);
    size_t idx = (size_t)(mix64((uint64_t)key) % m->cap);
    while (m->s[idx].occ && m->s[idx].key != key) idx = (idx + 1) % m->cap;
    if (!m->s[idx].occ) {
        m->s[idx].occ = 1;
        m->s[idx].key = key;
        m->len++;
    }
    m->s[idx].value = value;
}

static int64_t map_get(map_t *m, int64_t key) {
    size_t idx = (size_t)(mix64((uint64_t)key) % m->cap);
    while (m->s[idx].occ) {
        if (m->s[idx].key == key) return m->s[idx].value;
        idx = (idx + 1) % m->cap;
    }
    return 0;
}

int main(void) {
    int64_t seed = SEED;
    map_t m;
    m.cap = 8;
    m.len = 0;
    m.s = (slot_t *)calloc(m.cap, sizeof(slot_t));
    for (int64_t i = 0; i < 100000; i++) {
        map_set(&m, i, i * 13 + 17);
    }
    int64_t acc = 0;
    for (int64_t i = 0; i < 100000; i++) {
        acc = (acc + map_get(&m, i)) % 1000003;
    }
    printf("%lld\n", (long long)acc);
    (void)seed;
    free(m.s);
    return 0;
}
