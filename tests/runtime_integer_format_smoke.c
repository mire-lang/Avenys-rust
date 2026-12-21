// Integer text and parsing, including the values at the i64 limits.
//
// The direct formatter sizes its managed block from the decimal range of the
// value and writes the digits without a stack buffer. Negative values take
// the same path with a sign prefix, so small negative numbers must keep the
// same digit count as their positive magnitudes; a wrong range used to leave
// the prefix of a short negative string uninitialized.

#include "../src/runtime/runtime.h"

#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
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

static void check_format(int64_t value) {
    char *text = rt_i64_to_string(value);
    char expected[32];
    snprintf(expected, sizeof(expected), "%lld", (long long)value);
    if (text == NULL || strcmp(text, expected) != 0) {
        printf("  FAIL text of %lld is '%s', expected '%s'\n",
               (long long)value, text ? text : "(null)", expected);
        failures++;
        if (text) rt_managed_free(text);
        return;
    }
    if (rt_string_to_i64(text) != value) {
        printf("  FAIL text of %lld does not read back as the same value\n",
               (long long)value);
        failures++;
    }
    rt_managed_free(text);
}

static void test_format_and_parse(void) {
    static const int64_t values[] = {
        0, 1, -1, 7, -7, 9, -9, 10, -10, 11, -11, 99, -99,
        100, -100, 101, -101, 999, -999, 1000, -1000,
        9999, -9999, 10000, -10000, 99999, -99999, 100000, -100000,
        1234567, -1234567, 123456789, -123456789,
        2147483647LL, -2147483648LL, 4294967295LL, -4294967295LL,
        4294967296LL, -4294967296LL,
        INT64_MAX, INT64_MIN,
    };
    for (size_t index = 0; index < sizeof(values) / sizeof(values[0]); index++) {
        check_format(values[index]);
    }
    check(failures == 0, "every integer keeps its text and reads back");
}

static void test_parse_edges(void) {
    static const struct { const char *text; int64_t expected; } cases[] = {
        {"0", 0},
        {"  +42xyz", 42},
        {"-17", -17},
        {"abc", 0},
        {"-", 0},
        {"", 0},
        {"9223372036854775807", INT64_MAX},
        {"9223372036854775808", INT64_MAX},
        {"-9223372036854775808", INT64_MIN},
        {"-9223372036854775809", INT64_MIN},
        {"999999999999999999999999999", INT64_MAX},
        {"-999999999999999999999999999", INT64_MIN},
        {" \t\n\r\v\f12345", 12345},
    };
    for (size_t index = 0; index < sizeof(cases) / sizeof(cases[0]); index++) {
        if (rt_string_to_i64(cases[index].text) != cases[index].expected) {
            printf("  FAIL parsing '%s'\n", cases[index].text);
            failures++;
        }
    }
    check(failures == 0, "parsing handles whitespace, signs and saturation");
}

int main(void) {
    test_format_and_parse();
    test_parse_edges();
    if (failures) {
        printf("%d integer format check(s) failed\n", failures);
        return 1;
    }
    printf("all integer format checks passed\n");
    return 0;
}
