// The text of a number of floating point.
//
// The runtime used to write the text of a number with `%g`, and `%g` has six
// significant digits: 1.23456789012345 was written as 1.23457. A program
// that read the text back got a different number, and the text of a number
// is a promise that the number survives the trip.
//
// The contract this smoke pins:
//
//   1. The text reads back as the same number. Every value the smoke tries
//      is written and read again, and the two must be the same bits.
//   2. The text is the shortest one that reads back as the number. A number
//      that needs three digits does not get seventeen.
//   3. The whole numbers and the simple fractions keep their plain form:
//      100 is "100" and not "1e+02".

#include "../src/runtime/runtime.h"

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

// Write the text of a number and read it back.
static int round_trips(double value, char *text, size_t size) {
    int length = rt_format_f64(text, size, value);
    if (length < 0) return 0;
    char *end = NULL;
    double parsed = strtod(text, &end);
    if (end == NULL || *end != '\0') return 0;
    return parsed == value;
}

static void test_the_digits_survive(void) {
    char text[64];

    // The value `%g` lost: six significant digits are not enough.
    double lost = 1.23456789012345;
    int length = rt_format_f64(text, sizeof(text), lost);
    check(length > 0 && strcmp(text, "1.23456789012345") == 0,
          "the text of a number keeps every digit of the number");
    check(round_trips(lost, text, sizeof(text)),
          "the text of a number reads back as the same number");

    double pi = 3.14159265358979;
    rt_format_f64(text, sizeof(text), pi);
    check(round_trips(pi, text, sizeof(text)),
          "the text of pi reads back as the same number");

    check(round_trips(0.1, text, sizeof(text)),
          "the text of a tenth reads back as the same number");
    check(round_trips(1.0e300, text, sizeof(text)),
          "the text of a very large number reads back as the same number");
    check(round_trips(1.0e-300, text, sizeof(text)),
          "the text of a very small number reads back as the same number");
    check(round_trips(0.0, text, sizeof(text)),
          "the text of a zero reads back as the same number");
    check(round_trips(-2.5, text, sizeof(text)),
          "the text of a negative number reads back as the same number");

    // The text of this number with two digits is "1.2e+06" — seven bytes,
    // and not the number — and the text with seven digits is "1234567" —
    // seven bytes, and the number. The text of the same length that does
    // not read back as the number must not be the one that is kept.
    double seven_digits = 1234567.0;
    rt_format_f64(text, sizeof(text), seven_digits);
    check(strcmp(text, "1234567") == 0,
          "the text of a number keeps the digits that are the number");
    check(round_trips(seven_digits, text, sizeof(text)),
          "the text of a number of seven digits reads back as the same number");
}

static void test_the_text_is_the_shortest_one(void) {
    char text[64];

    rt_format_f64(text, sizeof(text), 100.0);
    check(strcmp(text, "100") == 0, "a whole number keeps its plain form");

    rt_format_f64(text, sizeof(text), 0.5);
    check(strcmp(text, "0.5") == 0, "a simple fraction keeps its plain form");

    rt_format_f64(text, sizeof(text), 0.1);
    check(strcmp(text, "0.1") == 0, "a tenth keeps its plain form");
}

static void test_every_value_of_a_sweep_survives(void) {
    // A sweep of the values a program runs into: the text of each of them
    // has to read back as the same number.
    char text[64];
    int failures_before = failures;
    for (int index = 1; index <= 2000; index++) {
        double value = (double)index / 7.0;
        if (!round_trips(value, text, sizeof(text))) {
            check(0, "the text of a value of the sweep reads back as the number");
            return;
        }
        value = (double)index * 1.0e-7;
        if (!round_trips(value, text, sizeof(text))) {
            check(0, "the text of a small value of the sweep reads back as the number");
            return;
        }
        value = (double)index * 1.0e17;
        if (!round_trips(value, text, sizeof(text))) {
            check(0, "the text of a large value of the sweep reads back as the number");
            return;
        }
    }
    check(failures == failures_before,
          "every value of the sweep reads back as the same number");
}

static void test_the_single_precision(void) {
    char text[64];
    float value = 1.2345678f;
    int length = rt_format_f32(text, sizeof(text), value);
    check(length > 0, "the text of a number of single precision is written");
    char *end = NULL;
    float parsed = strtof(text, &end);
    check(end != NULL && *end == '\0' && parsed == value,
          "the text of a number of single precision reads back as the same number");
}

static void test_the_buffer_is_respected(void) {
    char text[8];
    int length = rt_format_f64(text, sizeof(text), 1.23456789012345);
    // The text does not fit in eight bytes: the answer says so, and the
    // buffer holds a text that is cut short.
    check(length >= (int)sizeof(text), "a text that does not fit says so");
    check(rt_format_f64(NULL, 0, 1.0) < 0, "no buffer is an error");
}

int main(void) {
    printf("the text of a number of floating point\n");
    test_the_digits_survive();
    test_the_text_is_the_shortest_one();
    test_every_value_of_a_sweep_survives();
    test_the_single_precision();
    test_the_buffer_is_respected();

    if (failures) {
        printf("FAILURES: %d\n", failures);
        return 1;
    }
    printf("all numeric format checks passed\n");
    return 0;
}
