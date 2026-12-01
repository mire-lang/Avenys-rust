#include "runtime.h"
#define _GNU_SOURCE
#include <math.h>
#include <stdint.h>
#include <stdlib.h>
#include <float.h>

// The math the runtime still owns.
//
// The arithmetic that the language can express is in Mire now: the square
// root, the power, the exponential, the logarithm, the integer arithmetic
// and the reductions over a list of numbers all live in `mire::runtime`,
// and they are the ones a program should call. What is left here is the
// part the language has no expression for — the trigonometric functions,
// the error functions, the special values — plus the rounding the
// compiler's `round`, `floor` and `ceil` builtins reach.

double rt_math_pi(void) { return 3.14159265358979323846; }
double rt_math_e(void) { return 2.71828182845904523536; }
double rt_math_tau(void) { return 6.28318530717958647692; }

double rt_math_sin(double value) { return sin(value); }
double rt_math_cos(double value) { return cos(value); }
double rt_math_tan(double value) { return tan(value); }
double rt_math_atan2(double y, double x) { return atan2(y, x); }
double rt_math_asin(double value) { return asin(value); }
double rt_math_acos(double value) { return acos(value); }
double rt_math_atan(double value) { return atan(value); }

// The square root stays here for now. `mire::runtime::math` has its own,
// written in Mire, and it is the one a program should call; but kioto's
// statistics and sum modules still name this symbol, and a symbol that a
// prebuilt package asks for cannot be taken away without breaking it.
double rt_math_sqrt(double value) { return sqrt(value); }

// The power and the absolute value stay for the same reason: mire-lib
// 2.1.0-beta still names `rt_math_pow` and `rt_math_fabs` from
// `mire::aux::pal`. The new `mire::runtime::math` implements both in Mire,
// and it is the one a program should call.
double rt_math_pow(double base, double exponent) { return pow(base, exponent); }
double rt_math_fabs(double value) { return fabs(value); }

// ── Rounding ───────────────────────────────────────────────────────────────
//
// The compiler's `round`, `floor` and `ceil` builtins reach these three.
// They are written without libm so that a program that rounds a number does
// not have to link the math library to do it: `floor`, `ceil` and `llround`
// are libm members, and a link that needs one of them needs -lm.
//
// The rules are libm's own. The floor is the largest integer not greater
// than the value, the ceiling the smallest integer not less than it, and
// the round breaks a tie away from zero.
//
// A value that is not a number has no integer to give, and the answer is
// zero. A value too large for an integer saturates at the end of the range,
// where the old conversion was undefined.

#define RT_MATH_I64_MAX 9223372036854775807LL
#define RT_MATH_I64_MIN (-9223372036854775807LL - 1)
// 2^63, the first double that is past the end of the integer range.
#define RT_MATH_I64_LIMIT 9223372036854775808.0

static int64_t rt_math_truncate_i64(double value) {
    // The conversion rounds toward zero. The caller has already made sure
    // the value is inside the range of an integer.
    return (int64_t)value;
}

int64_t rt_math_floor(double value) {
    if (value != value) return 0;
    if (value >= RT_MATH_I64_LIMIT) return RT_MATH_I64_MAX;
    if (value < -RT_MATH_I64_LIMIT) return RT_MATH_I64_MIN;
    int64_t whole = rt_math_truncate_i64(value);
    if (value < 0.0 && (double)whole != value) whole -= 1;
    return whole;
}

int64_t rt_math_ceil(double value) {
    if (value != value) return 0;
    if (value >= RT_MATH_I64_LIMIT) return RT_MATH_I64_MAX;
    if (value < -RT_MATH_I64_LIMIT) return RT_MATH_I64_MIN;
    int64_t whole = rt_math_truncate_i64(value);
    if (value > 0.0 && (double)whole != value) whole += 1;
    return whole;
}

int64_t rt_math_round(double value) {
    if (value != value) return 0;
    if (value >= RT_MATH_I64_LIMIT) return RT_MATH_I64_MAX;
    if (value < -RT_MATH_I64_LIMIT) return RT_MATH_I64_MIN;
    int64_t whole = rt_math_truncate_i64(value);
    // The difference is exact: a double below 2^52 has an exact fractional
    // part, and a double at or above it has none.
    double difference = value - (double)whole;
    if (difference >= 0.5) return whole + 1;
    if (difference <= -0.5) return whole - 1;
    return whole;
}

double rt_math_trunc(double value) { return trunc(value); }
double rt_math_fmod(double x, double y) { return fmod(x, y); }
double rt_math_remainder(double x, double y) { return remainder(x, y); }
double rt_math_fma(double x, double y, double z) { return fma(x, y, z); }
double rt_math_copysign(double x, double y) { return copysign(x, y); }
double rt_math_frexp(double value, int *exponent) { return frexp(value, exponent); }
double rt_math_ldexp(double value, int i) { return ldexp(value, i); }
double rt_math_nextafter(double x, double y) { return nextafter(x, y); }
double rt_math_ulp(double value) { return nextafter(value, INFINITY) - value; }
double rt_math_modf(double value, double *iptr) {
    double intpart;
    double frac = modf(value, &intpart);
    *iptr = intpart;
    return frac;
}

int64_t rt_math_isfinite(double value) { return isfinite(value); }
int64_t rt_math_isinf(double value) { return isinf(value); }
int64_t rt_math_isnan(double value) { return isnan(value); }
int64_t rt_math_isclose(double a, double b, double rel_tol, double abs_tol) {
    double diff = fabs(a - b);
    if (diff <= abs_tol) return 1;
    if (diff <= rel_tol * fmax(fabs(a), fabs(b))) return 1;
    return 0;
}

double rt_math_cbrt(double value) { return cbrt(value); }
double rt_math_exp2(double value) { return exp2(value); }
double rt_math_expm1(double value) { return expm1(value); }
double rt_math_log2(double value) { return log2(value); }
double rt_math_log1p(double value) { return log1p(value); }

double rt_math_sinh(double value) { return sinh(value); }
double rt_math_cosh(double value) { return cosh(value); }
double rt_math_tanh(double value) { return tanh(value); }
double rt_math_asinh(double value) { return asinh(value); }
double rt_math_acosh(double value) { return acosh(value); }
double rt_math_atanh(double value) { return atanh(value); }

double rt_math_erf(double value) { return erf(value); }
double rt_math_erfc(double value) { return erfc(value); }
double rt_math_gamma(double value) { return tgamma(value); }
double rt_math_lgamma(double value) { return lgamma(value); }

double rt_math_degrees(double value) { return value * 180.0 / rt_math_pi(); }
double rt_math_radians(double value) { return value * rt_math_pi() / 180.0; }

double rt_math_inf(void) { return INFINITY; }
double rt_math_neg_inf(void) { return -INFINITY; }
double rt_math_nan(void) { return NAN; }
double rt_math_epsilon(void) { return DBL_EPSILON; }

double rt_math_hypot(double x, double y) { return hypot(x, y); }

double rt_math_dist(void *p, void *q) {
    int64_t len_p = rt_list_len(p);
    int64_t len_q = rt_list_len(q);
    if (len_p != len_q || len_p <= 0) return NAN;
    double sum = 0.0;
    for (int64_t i = 0; i < len_p; i++) {
        double pi = rt_read_f64((char *)p + i * 8);
        double qi = rt_read_f64((char *)q + i * 8);
        double diff = pi - qi;
        sum += diff * diff;
    }
    return sqrt(sum);
}

double rt_math_fsum(void *list) {
    int64_t len = rt_list_len(list);
    if (len <= 0) return 0.0;
    double sum = 0.0;
    double c = 0.0;
    for (int64_t i = 0; i < len; i++) {
        double y = rt_read_f64((char *)list + i * 8) - c;
        double t = sum + y;
        c = (t - sum) - y;
        sum = t;
    }
    return sum;
}

double rt_math_prod(void *list, double start) {
    int64_t len = rt_list_len(list);
    double result = start;
    for (int64_t i = 0; i < len; i++) {
        result *= rt_read_f64((char *)list + i * 8);
    }
    return result;
}

double rt_math_sumprod(void *p, void *q) {
    int64_t len_p = rt_list_len(p);
    int64_t len_q = rt_list_len(q);
    if (len_p != len_q || len_p <= 0) return 0.0;
    double sum = 0.0;
    for (int64_t i = 0; i < len_p; i++) {
        double pi = rt_read_f64((char *)p + i * 8);
        double qi = rt_read_f64((char *)q + i * 8);
        sum += pi * qi;
    }
    return sum;
}

// Simple leaf functions for call_overhead benchmark
int64_t rt_math_leaf_add(int64_t a, int64_t b) { return a + b; }
int64_t rt_math_leaf_mul(int64_t a, int64_t b) { return a * b; }

void *rt_math_range_i64(int64_t end) {
    return rt_math_range_step_i64(0, end, 1);
}

void *rt_math_range_between_i64(int64_t start, int64_t end) {
    return rt_math_range_step_i64(start, end, start <= end ? 1 : -1);
}

void *rt_math_range_step_i64(int64_t start, int64_t end, int64_t step) {
    void *result = rt_list_create(8, 8);
    if (!result || step == 0) return result;
    if (step > 0) {
        for (int64_t value = start; value < end; value += step) {
            result = rt_list_push_i64(result, value);
        }
    } else {
        for (int64_t value = start; value > end; value += step) {
            result = rt_list_push_i64(result, value);
        }
    }
    return result;
}
