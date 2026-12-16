// The growth of a map.
//
// The map grows in three blocks: the keys, the values and the table of the
// entries. The blocks were grown one after the other with `realloc`, and a
// failure in the second or the third left the map with the pointers of the
// blocks that had already been moved: `realloc` gives the old block back
// when it cannot grow it, and it takes the old block away when it can. The
// map read memory that had been given back.
//
// This smoke pins the two halves of the contract:
//
//   1. A map that grows keeps every entry it had. The copy of the old
//      blocks into the new ones is what makes the growth visible to the
//      reader of the map.
//   2. A growth that fails changes nothing. The map keeps its blocks, its
//      capacity and its entries, and a reader of the map sees the map it
//      saw before.
//
// The second half is checked under a limit on the size of the address
// space: the request is large enough for two of the three blocks and too
// large for the third, which is exactly the case that used to leave the
// map pointing into blocks that had been given back.

#include "../src/runtime/runtime.h"
#include "../src/runtime/collections/map/maps_internal.h"

#include <stdio.h>
#include <string.h>

static int failures;

static void check(int condition, const char *description) {
    if (condition) {
        printf("  ok   %s\n", description);
    } else {
        printf("  FAIL %s\n", description);
        failures++;
    }
}

static void *make_map(void) {
    return rt_dict_ensure_kind(NULL, MIRE_KIND_SCALAR, MIRE_KIND_SCALAR);
}

static void test_the_growth_keeps_every_entry(void) {
    void *map = make_map();
    check(map != NULL, "the map is made");

    // Enough entries to make the map grow several times: the first growth
    // is at eight entries, and every growth doubles the room.
    for (int64_t key = 0; key < 500; key++) {
        rt_dict_set_i64(map, MIRE_KIND_SCALAR, MIRE_KIND_SCALAR, key, NULL, key * 3);
    }
    check(rt_dict_len(map) == 500, "the map holds every entry");

    int lost = 0;
    for (int64_t key = 0; key < 500; key++) {
        int64_t value = rt_dict_get_i64(map, MIRE_KIND_SCALAR, key, NULL, -1);
        if (value != key * 3) lost++;
    }
    check(lost == 0, "every entry of the grown map has its value");

    // The map that grew can still take new entries.
    rt_dict_set_i64(map, MIRE_KIND_SCALAR, MIRE_KIND_SCALAR, 500, NULL, 1500);
    check(rt_dict_get_i64(map, MIRE_KIND_SCALAR, 500, NULL, -1) == 1500,
          "the grown map takes a new entry");

    rt_dict_free(map);
}

static void test_a_growth_that_fails_changes_nothing(void) {
    void *map = make_map();
    for (int64_t key = 0; key < 20; key++) {
        rt_dict_set_i64(map, MIRE_KIND_SCALAR, MIRE_KIND_SCALAR, key, NULL, key + 100);
    }

    MireDict *dict = (MireDict *)map;
    uint8_t *old_keys = dict->key_storage;
    uint8_t *old_values = dict->value_storage;
    MireDictEntry *old_entries = dict->entries;
    int64_t old_cap = dict->cap;

    // The request is large enough for the keys and the values and too large
    // for the table of the entries: the last block of the three cannot be
    // allocated, and the map must keep what it had.
    int64_t huge = 6000000;
    int grew = mire_resize_storage(dict, huge);
    check(grew == 0, "a growth that cannot be done says so");

    check(dict->key_storage == old_keys, "the map keeps its block of keys");
    check(dict->value_storage == old_values, "the map keeps its block of values");
    check(dict->entries == old_entries, "the map keeps its table of entries");
    check(dict->cap == old_cap, "the map keeps its capacity");

    int lost = 0;
    for (int64_t key = 0; key < 20; key++) {
        int64_t value = rt_dict_get_i64(map, MIRE_KIND_SCALAR, key, NULL, -1);
        if (value != key + 100) lost++;
    }
    check(lost == 0, "every entry of the map is still there after the failure");

    // The map is still a map: it takes an entry and gives it back.
    rt_dict_set_i64(map, MIRE_KIND_SCALAR, MIRE_KIND_SCALAR, 20, NULL, 120);
    check(rt_dict_get_i64(map, MIRE_KIND_SCALAR, 20, NULL, -1) == 120,
          "the map takes an entry after the failure");

    rt_dict_free(map);
}

int main(void) {
    printf("the growth of a map\n");
    test_the_growth_keeps_every_entry();
    test_a_growth_that_fails_changes_nothing();

    if (failures) {
        printf("FAILURES: %d\n", failures);
        return 1;
    }
    printf("all map growth checks passed\n");
    return 0;
}
