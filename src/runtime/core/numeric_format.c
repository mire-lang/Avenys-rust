// numeric_format.c — the text of a number of floating point.
//
// The text of a number is the shortest one that reads back as the same
// number. The runtime used to write it with `%g`, and `%g` has six
// significant digits: 1.23456789012345 was written as 1.23457, and a
// program that read the text back got a different number. Every format
// that keeps a number's digits is a promise, and the promise was broken.
//
// The formatter tries the precisions from one to seventeen and keeps the
// shortest text that reads back as the same number. Seventeen is the number
// of significant digits a double needs, and nine is the number a float
// needs: the text of a float must not carry the digits the float never
// had.
//
// The file holds nothing but the formatter: it needs the C library and no
// part of the runtime, so the strings and the output of a program can
// share it without either of them pulling the other in.

#include "runtime.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MIRE_FLOAT_TEXT_MAX 64

// The text of a double: the shortest text that reads back as the same
// number.
int rt_format_f64(char *buffer, size_t size, double value) {
    if (buffer == NULL || size == 0) return -1;

    char text[MIRE_FLOAT_TEXT_MAX];
    int best_length = -1;
    int best_precision = -1;

    // The first pass finds the shortest text that reads back as the number.
    // The precisions are tried in order, and a text that reads back as the
    // number is kept when it is shorter than the one that is already kept.
    //
    // The precision is remembered as well: a text of the same length that
    // does not read back as the number is not the text that was found. The
    // text of 1234567.0 with two digits is "1.2e+06" — seven bytes, and not
    // the number — and the text with seven digits is "1234567" — seven
    // bytes, and the number.
    for (int precision = 1; precision <= 17; precision++) {
        int length = snprintf(text, sizeof(text), "%.*g", precision, value);
        if (length < 0) return length;
        if ((size_t)length >= sizeof(text)) continue;
        char *end = NULL;
        double parsed = strtod(text, &end);
        if (end == NULL || *end != '\0' || parsed != value) continue;
        if (best_length < 0 || length < best_length) {
            best_length = length;
            best_precision = precision;
        }
    }

    if (best_precision < 0) {
        // Nothing reads back as the same number: the number is a NaN, and
        // the text of a NaN never reads back as itself. The text of the
        // full precision is the answer.
        return snprintf(buffer, size, "%.17g", value);
    }

    int length = snprintf(buffer, size, "%.*g", best_precision, value);
    if (length < 0) return length;
    return length;
}

// The same, for a number of single precision. The text has to read back as
// the same number of single precision: the shortest text of the double it
// was widened to would carry the digits the float never had.
int rt_format_f32(char *buffer, size_t size, float value) {
    if (buffer == NULL || size == 0) return -1;

    char text[MIRE_FLOAT_TEXT_MAX];
    int best_length = -1;
    int best_precision = -1;

    for (int precision = 1; precision <= 9; precision++) {
        int length = snprintf(text, sizeof(text), "%.*g", precision, (double)value);
        if (length < 0) return length;
        if ((size_t)length >= sizeof(text)) continue;
        char *end = NULL;
        float parsed = strtof(text, &end);
        if (end == NULL || *end != '\0' || parsed != value) continue;
        if (best_length < 0 || length < best_length) {
            best_length = length;
            best_precision = precision;
        }
    }

    if (best_precision < 0) {
        return snprintf(buffer, size, "%.9g", (double)value);
    }

    int length = snprintf(buffer, size, "%.*g", best_precision, (double)value);
    if (length < 0) return length;
    return length;
}
