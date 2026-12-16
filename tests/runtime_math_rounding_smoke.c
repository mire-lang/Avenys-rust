// The rounding the compiler's builtins reach, without libm.
//
// The test links without -lm: the rounding functions are written so that a
// program that rounds a number does not have to bring the math library
// with it. The other functions in math.c are libm's, and the linker drops
// them because nothing here calls them.

#include "../src/runtime/runtime.h"

#include <stdint.h>
#include <stdio.h>

static int failures;

static void check_i64(const char *what, int64_t got, int64_t expected) {
    if (got != expected) {
        fprintf(stderr, "%s: got %lld, expected %lld\n", what, (long long)got,
                (long long)expected);
        failures++;
    }
}

int main(void) {
    check_i64("floor(2.7)", rt_math_floor(2.7), 2);
    check_i64("floor(-2.7)", rt_math_floor(-2.7), -3);
    check_i64("ceil(2.7)", rt_math_ceil(2.7), 3);
    check_i64("ceil(-2.7)", rt_math_ceil(-2.7), -2);
    check_i64("round(2.5)", rt_math_round(2.5), 3);
    check_i64("round(-2.5)", rt_math_round(-2.5), -3);
    check_i64("round(2.4)", rt_math_round(2.4), 2);
    check_i64("floor(0.0)", rt_math_floor(0.0), 0);
    check_i64("floor(-0.5)", rt_math_floor(-0.5), -1);
    check_i64("ceil(-0.5)", rt_math_ceil(-0.5), 0);

    // A whole number is its own floor, its own ceiling and its own round,
    // however large it is.
    check_i64("floor(1000000000000000.0)", rt_math_floor(1000000000000000.0),
              1000000000000000LL);
    check_i64("round(1000000000000000.0)", rt_math_round(1000000000000000.0),
              1000000000000000LL);

    // A number that is not a number has no integer to give.
    check_i64("floor(nan)", rt_math_floor(0.0 / 0.0), 0);
    check_i64("round(nan)", rt_math_round(0.0 / 0.0), 0);

    // A number too large for an integer saturates at the end of the range.
    check_i64("floor(huge)", rt_math_floor(1.0e300), 9223372036854775807LL);
    check_i64("ceil(huge)", rt_math_ceil(1.0e300), 9223372036854775807LL);
    check_i64("round(huge)", rt_math_round(1.0e300), 9223372036854775807LL);
    check_i64("floor(-huge)", rt_math_floor(-1.0e300),
              -9223372036854775807LL - 1);
    check_i64("round(-huge)", rt_math_round(-1.0e300),
              -9223372036854775807LL - 1);

    if (failures) {
        fprintf(stderr, "runtime math rounding: %d check(s) failed\n", failures);
        return 1;
    }
    puts("Runtime rounding works without libm.");
    return 0;
}
