// The detection of a managed pointer.
//
// A managed string carries a header in front of its bytes. The runtime asks
// "is this address the start of a managed string?" before it reads a header,
// and the answer has to be "no" for an address that points into the middle
// of a string: what strstr() returns, and what `pos + from_len` returns in
// rt_strings_replace.
//
// The answer used to come from one bit of the flags word, and the bytes of
// the middle of a string carry that bit once every two hundred and fifty-six
// strings. When the bit was there, the bytes in front of the address were
// read as a header: the length that came out of them was a number of
// gigabytes, and it went straight into the size of a copy.
//
// This smoke pins the answer for an address whose bytes are crafted to look
// like a header: the address is not the start of a managed string, and the
// runtime must say so.

#include "../src/runtime/runtime.h"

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

// A string whose bytes are crafted so that the address 64 bytes into it
// looks like the start of a managed string.
//
// The header of a block sits in front of the bytes of the string, so the
// bytes at 32..63 are read as a header when the address at 64 is asked
// about. The words are written so that the flags word of the header carries
// the mark of a managed string, and so that the length in front of it is
// small: the address passes every check that reads the flags word alone.
static char *make_a_string_with_a_crafted_middle(void) {
    char content[100];
    memset(content, 'x', sizeof(content));
    // The length of the crafted header: 8.
    content[32] = 0x08;
    // The capacity of the crafted header: 16.
    content[40] = 0x10;
    content[44] = 0x10;
    // The flags of the crafted header: the mark of a managed string.
    content[48] = 0x01;
    content[52] = 0x01;
    // The reference count of the crafted header: 1.
    content[56] = 0x01;
    // The mark of the allocator is left out on purpose: a string that the
    // allocator made never carries it in its bytes.
    content[60] = 0x00;
    return rt_managed_from_slice(content, sizeof(content));
}

static void test_the_start_of_a_string_is_managed(void) {
    char *value = make_a_string_with_a_crafted_middle();
    check(value != NULL, "the string is made");
    check(rt_managed_is_managed(value), "the start of the string is managed");
    check(rt_managed_len(value) == 100, "the length of the string is its length");
    rt_managed_free(value);
}

static void test_the_middle_of_a_string_is_not_managed(void) {
    char *value = make_a_string_with_a_crafted_middle();
    char *inside = value + 64;

    check(!rt_managed_is_managed(inside),
          "the middle of a string is not the start of a managed string");
    check(!rt_managed_contains(inside),
          "the middle of a string is not a managed string");

    // The length of the string that starts at the address is the length of
    // the bytes that are left, and not the length of the crafted header.
    size_t length = rt_managed_len(inside);
    check(length != 8, "the middle of a string does not have the length of a header");
    check(length == 36, "the length of the middle of a string is the length of its bytes");

    rt_managed_free(inside);
    // The release of an address that is not the start of a managed string
    // must leave the string alone.
    check(rt_managed_len(value) == 100,
          "the release of the middle of a string leaves the string alone");
    check(value[0] == 'x' && value[99] == 'x',
          "the bytes of the string are the bytes it was made with");

    rt_managed_free(value);
}

static void test_a_pointer_outside_the_arena_is_not_managed(void) {
    static const char foreign[] = "not managed by the runtime";
    check(!rt_managed_is_managed(foreign), "a literal is not a managed string");
    check(!rt_managed_is_managed(NULL), "nothing is not a managed string");
}

int main(void) {
    printf("the detection of a managed pointer\n");
    test_the_start_of_a_string_is_managed();
    test_the_middle_of_a_string_is_not_managed();
    test_a_pointer_outside_the_arena_is_not_managed();

    if (failures) {
        printf("FAILURES: %d\n", failures);
        return 1;
    }
    printf("all managed pointer checks passed\n");
    return 0;
}
