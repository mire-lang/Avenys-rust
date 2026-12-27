#include "runtime.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// ── Internal helpers ──────────────────────────────────────────────────

static size_t str_byte_len(const char *s) {
    if (s == NULL) return 0;
    // Only read the header for strings confirmed to be in the managed table
    if (rt_managed_is_managed(s)) {
        MireManagedString *hdr = rt_string_header(s);
        return hdr->len;
    }
    return strlen(s);
}

char *rt_string_copy(const char *value) {
    if (value == NULL) return rt_managed_from_slice("", 0);
    return rt_managed_from_slice(value, str_byte_len(value));
}

char *rt_string_concat(const char *left, const char *right) {
    if (left == NULL) left = "";
    if (right == NULL) right = "";
    // tcc does not inline str_byte_len, and this is the hot path of every
    // concatenation: ask the managed test once per side and read the header
    // directly when it answers yes.
    size_t llen;
    if (rt_managed_is_managed(left)) {
        llen = ((MireManagedString *)(left - offsetof(MireManagedString, data)))->len;
    } else {
        llen = strlen(left);
    }
    size_t rlen;
    if (rt_managed_is_managed(right)) {
        rlen = ((MireManagedString *)(right - offsetof(MireManagedString, data)))->len;
    } else {
        rlen = strlen(right);
    }
    char *out = rt_managed_alloc(llen + rlen);
    if (out == NULL) return rt_managed_from_slice("", 0);
    memcpy(out, left, llen);
    memcpy(out + llen, right, rlen);
    out[llen + rlen] = '\0';
    return out;
}

// Fast path for concatenating a literal prefix with a small integer.
// Avoids the intermediate integer-to-string allocation.
char *rt_string_concat_literal_i64(const char *prefix, int64_t value) {
    if (prefix == NULL) prefix = "";
    if (value >= 0 && value < 10000) {
        // Use the same cache as rt_i64_to_string
        static char cache[10000][5];
        static uint8_t cache_len[10000];
        static int cache_init = 0;
        if (!cache_init) {
            for (int i = 0; i < 10000; i++) {
                int v = i;
                int n = 0;
                char *buf = cache[i];
                if (v >= 1000) { buf[n++] = '0' + v / 1000; v %= 1000; }
                if (v >= 100 || n) { buf[n++] = '0' + v / 100; v %= 100; }
                if (v >= 10 || n) { buf[n++] = '0' + v / 10; v %= 10; }
                buf[n++] = '0' + v;
                cache_len[i] = n;
            }
            cache_init = 1;
        }
        size_t plen = str_byte_len(prefix);
        size_t vlen = cache_len[value];
        char *out = rt_managed_alloc(plen + vlen);
        if (out == NULL) return rt_managed_from_slice("", 0);
        memcpy(out, prefix, plen);
        memcpy(out + plen, cache[value], vlen);
        out[plen + vlen] = '\0';
        return out;
    }
    // Fallback for values outside cache range
    char *vstr = rt_i64_to_string(value);
    return rt_string_concat(prefix, vstr);
}

// Append a literal prefix plus an integer without allocating the intermediate
// string normally produced by `str::concat::literal::i64`.
char *rt_string_append_literal_i64_owned(char *value, const char *prefix, int64_t number) {
    if (!prefix) prefix = "";
    char reversed[20];
    char suffix[256];
    size_t digits = 0;
    if (number >= 0 && number <= 9) {
        reversed[digits++] = (char)('0' + number);
    } else {
        uint64_t magnitude = number < 0
            ? (uint64_t)(-(number + 1)) + 1
            : (uint64_t)number;
        do {
            reversed[digits++] = (char)('0' + magnitude % 10);
            magnitude /= 10;
        } while (magnitude != 0);
    }

    size_t suffix_len = 0;
    if (number < 0) suffix[suffix_len++] = '-';
    while (digits != 0) suffix[suffix_len++] = reversed[--digits];
    size_t prefix_len = str_byte_len(prefix);
    if (prefix_len < sizeof(suffix) - suffix_len) {
        memmove(suffix + prefix_len, suffix, suffix_len);
        if (prefix_len > 0) memcpy(suffix, prefix, prefix_len);
        suffix_len += prefix_len;
        suffix[suffix_len] = '\0';
        if (value && rt_managed_try_append_owned(value, suffix, suffix_len)) {
            // The assignment that receives this result releases its old
            // value, exactly as the regular Mire wrapper does.
            return value;
        }
        return rt_string_concat(value, suffix);
    }

    char *part = rt_string_concat_literal_i64(prefix, number);
    char *result = rt_string_append_owned(value, part);
    rt_managed_free(part);
    return result;
}

__attribute__((noinline)) char *rt_string_concat_n(size_t count, const char *const *parts) {
    if (count == 0) return rt_managed_from_slice("", 0);
    if (count == 1) {
        if (parts[0] == NULL) return rt_managed_from_slice("", 0);
        return rt_managed_from_slice(parts[0], str_byte_len(parts[0]));
    }

    // Calculate total length
    size_t total_len = 0;
    for (size_t i = 0; i < count; i++) {
        if (parts[i] != NULL) {
            total_len += str_byte_len(parts[i]);
        }
    }

    char *out = rt_managed_alloc(total_len);
    if (out == NULL) return rt_managed_from_slice("", 0);

    size_t pos = 0;
    for (size_t i = 0; i < count; i++) {
        if (parts[i] != NULL) {
            size_t len = str_byte_len(parts[i]);
            memcpy(out + pos, parts[i], len);
            pos += len;
        }
    }
    out[pos] = '\0';
    return out;
}

// Fast memory copy: the compiler lowers this to LLVM memcpy intrinsic
// for vectorized memcpy. The C fallback is a simple memcpy.
void rt_memcpy_fast(void *dst, const void *src, int64_t size) {
    if (size <= 0) return;
    memcpy(dst, src, (size_t)size);
}

int64_t rt_strings_char_at(const char *s, int64_t index) {
    if (!s || index < 0) return 0;
    size_t len = str_byte_len(s);
    if ((size_t)index >= len) return 0;
    return (unsigned char)s[index];
}

// Build a managed one-byte string without interpreting the byte as UTF-8.
// This is required by binary-safe protocol codecs; callers validate that the
// numeric value is in the byte range before reaching the runtime boundary.
char *rt_str_from_byte(int64_t byte_value) {
    unsigned char byte = (unsigned char)(byte_value & 0xff);
    return rt_managed_from_slice((const char *)&byte, 1);
}

char *rt_strings_repeat(const char *input, int64_t count) {
    if (!input || count <= 0) return rt_managed_from_slice("", 0);
    size_t len = str_byte_len(input);
    if (len == 0) return rt_managed_from_slice("", 0);
    if (count == 1) return rt_managed_from_slice(input, len);

    size_t repeat_count = (size_t)count;
    if (len > SIZE_MAX / repeat_count) return rt_managed_from_slice("", 0);
    size_t total = len * repeat_count;
    char *out = rt_managed_alloc(total);
    if (!out) return rt_managed_from_slice("", 0);
    for (size_t i = 0; i < repeat_count; i++) memcpy(out + (i * len), input, len);
    out[total] = '\0';
    return out;
}

char *rt_string_append_owned(char *value, const char *suffix) {
    if (value == NULL) return rt_string_copy(suffix);
    if (suffix == NULL) return value;
    size_t vlen = str_byte_len(value);
    size_t slen = str_byte_len(suffix);
    if (slen > SIZE_MAX - vlen) return rt_managed_from_slice("", 0);
    if (rt_managed_try_append_owned(value, suffix, slen)) return value;
    char *result = rt_managed_alloc(vlen + slen);
    if (result == NULL) {
        return rt_string_concat(value, suffix);
    }
    if (vlen > 0) memcpy(result, value, vlen);
    if (slen > 0) memcpy(result + vlen, suffix, slen);
    result[vlen + slen] = '\0';
    return result;
}

char *rt_i64_to_string(int64_t value) {
    // Fast integer-to-string using two-digit lookup table to avoid division.
    // This is significantly faster than the division loop for small integers.
    static const char digits_tbl[201] =
        "00010203040506070809"
        "10111213141516171819"
        "20212223242526272829"
        "30313233343536373839"
        "40414243444546474849"
        "50515253545556575859"
        "60616263646566676869"
        "70717273747576777879"
        "80818283848586878889"
        "90919293949596979899";

    // Cache for small non-negative integers (0-9999).
    // These cover the common cases in benchmarks like map_ops (i % 1024).
    static char cache[10000][5];
    static uint8_t cache_len[10000];
    static int cache_init = 0;
    if (!cache_init) {
        for (int i = 0; i < 10000; i++) {
            int v = i;
            int n = 0;
            char *buf = cache[i];
            if (v >= 1000) { buf[n++] = '0' + v / 1000; v %= 1000; }
            if (v >= 100 || n) { buf[n++] = '0' + v / 100; v %= 100; }
            if (v >= 10 || n) { buf[n++] = '0' + v / 10; v %= 10; }
            buf[n++] = '0' + v;
            cache_len[i] = n;
        }
        cache_init = 1;
    }

    if (value >= 0 && value < 10000) {
        return rt_managed_from_slice(cache[value], cache_len[value]);
    }

    int neg = value < 0;
    // Negating INT64_MIN would overflow; convert through its unsigned
    // magnitude the same way rt_i128_to_string does.
    uint64_t u = neg ? (uint64_t)(-(value + 1)) + 1 : (uint64_t)value;

    // The number of digits is known from the ranges of the decimal values.
    // Sizing the block once lets the digits be written straight into it,
    // without a stack buffer, a reversal and a second copy.
    int digits;
    if (u < 10ULL) digits = 1;
    else if (u < 100ULL) digits = 2;
    else if (u < 1000ULL) digits = 3;
    else if (u < 10000ULL) digits = 4;
    else if (u < 100000ULL) digits = 5;
    else if (u < 1000000ULL) digits = 6;
    else if (u < 10000000ULL) digits = 7;
    else if (u < 100000000ULL) digits = 8;
    else if (u < 1000000000ULL) digits = 9;
    else if (u < 10000000000ULL) digits = 10;
    else if (u < 100000000000ULL) digits = 11;
    else if (u < 1000000000000ULL) digits = 12;
    else if (u < 10000000000000ULL) digits = 13;
    else if (u < 100000000000000ULL) digits = 14;
    else if (u < 1000000000000000ULL) digits = 15;
    else if (u < 10000000000000000ULL) digits = 16;
    else if (u < 100000000000000000ULL) digits = 17;
    else if (u < 1000000000000000000ULL) digits = 18;
    else if (u < 10000000000000000000ULL) digits = 19;
    else digits = 20;

    size_t total = (size_t)digits + (size_t)neg;
    char *out = rt_managed_alloc(total);
    if (out == NULL) return rt_managed_from_slice("", 0);

    char *end = out + total;
    *end = '\0';
    char *p = end;
    while (u >= 100) {
        uint64_t q;
        if (u <= 4294967295ULL) {
            // floor(2^37 / 100) rounded up, exact for every 32-bit value.
            // tcc turns `u / 100` into a 64-bit div instruction; the
            // multiply and shift are a few cycles instead.
            q = ((uint64_t)(uint32_t)u * 1374389535ULL) >> 37;
        } else {
            q = u / 100;
        }
        uint64_t r = u - q * 100;
        p -= 2;
        p[0] = digits_tbl[r * 2];
        p[1] = digits_tbl[r * 2 + 1];
        u = q;
    }
    if (u >= 10) {
        p -= 2;
        p[0] = digits_tbl[u * 2];
        p[1] = digits_tbl[u * 2 + 1];
    } else {
        *--p = (char)('0' + (int)u);
    }
    if (neg) *--p = '-';
    return out;
}

char *rt_bool_to_string(int64_t value) {
    return rt_managed_from_slice(value ? "true" : "false", value ? 4 : 5);
}

// The text of a number of floating point.
//
// The shortest text that reads back as the same number. `%g` has six
// significant digits and the rest of the number was lost:
// 1.23456789012345 was printed as 1.23457, and a program that read the text
// back got a different number. The formatter tries the precisions from one
// to seventeen and keeps the first whose text reads back as the same
// number.
char *rt_f64_to_string(double value) {
    char buf[64];
    int length = rt_format_f64(buf, sizeof(buf), value);
    if (length < 0) return rt_managed_from_slice("", 0);
    return rt_managed_from_slice(buf, (size_t)length);
}

char *rt_f32_to_string(float value) {
    char buf[64];
    int length = rt_format_f32(buf, sizeof(buf), value);
    if (length < 0) return rt_managed_from_slice("", 0);
    return rt_managed_from_slice(buf, (size_t)length);
}

char *rt_i128_to_string(i128_t value) {
    char buf[48];
    int n = 0;
    u128_t u;
    int neg = 0;
    if (value < 0) {
        neg = 1;
        u = (u128_t)(-(value + 1)) + 1;
    } else {
        u = (u128_t)value;
    }
    if (u == 0) {
        buf[n++] = '0';
    } else {
        while (u > 0) {
            buf[n++] = (char)('0' + (int)(u % 10));
            u /= 10;
        }
    }
    if (neg) buf[n++] = '-';
    for (int i = 0; i < n / 2; i++) {
        char tmp = buf[i];
        buf[i] = buf[n - 1 - i];
        buf[n - 1 - i] = tmp;
    }
    buf[n] = '\0';
    return rt_managed_from_slice(buf, n);
}

char *rt_u128_to_string(u128_t value) {
    char buf[48];
    int n = 0;
    if (value == 0) {
        buf[n++] = '0';
    } else {
        while (value > 0) {
            buf[n++] = (char)('0' + (int)(value % 10));
            value /= 10;
        }
    }
    for (int i = 0; i < n / 2; i++) {
        char tmp = buf[i];
        buf[i] = buf[n - 1 - i];
        buf[n - 1 - i] = tmp;
    }
    buf[n] = '\0';
    return rt_managed_from_slice(buf, n);
}

// Case mapping is ASCII-only on purpose. A UTF-8 string is a sequence of
// bytes, and mapping a byte in 0xC0..0xFE as if it were a Latin-1 letter
// rewrites the lead byte of a multi-byte sequence (0xC3 0x91 for "Ñ" becomes
// 0xE3 0x91, which is not valid UTF-8). Doing this correctly needs to decode
// code points; leaving bytes >= 0x80 alone is the honest behaviour at this
// layer, and it matches the minimal runtime.
char rt_unicode_to_lower(unsigned char c) {
    if (c >= 'A' && c <= 'Z') return (char)(c + 32);
    return (char)c;
}

char rt_unicode_to_upper(unsigned char c) {
    if (c >= 'a' && c <= 'z') return (char)(c - 32);
    return (char)c;
}

char *rt_string_to_upper(const char *value) {
    if (value == NULL) return rt_managed_from_slice("", 0);
    size_t len = str_byte_len(value);
    char *out = rt_managed_alloc(len);
    if (out == NULL) return rt_managed_from_slice("", 0);
    for (size_t i = 0; i < len; i++) {
        out[i] = rt_unicode_to_upper((unsigned char)value[i]);
    }
    out[len] = '\0';
    return out;
}

char *rt_string_to_lower(const char *value) {
    if (value == NULL) return rt_managed_from_slice("", 0);
    size_t len = str_byte_len(value);
    char *out = rt_managed_alloc(len);
    if (out == NULL) return rt_managed_from_slice("", 0);
    for (size_t i = 0; i < len; i++) {
        out[i] = rt_unicode_to_lower((unsigned char)value[i]);
    }
    out[len] = '\0';
    return out;
}

// ── Extended string operations ────────────────────────────────────────

int64_t rt_strings_contains(const char *input, const char *needle) {
    if (!input || !needle) return 0;
    return strstr(input, needle) != NULL ? 1 : 0;
}

char *rt_strings_replace(const char *input, const char *from, const char *to) {
    if (!input) input = "";
    if (!from || !*from) return rt_managed_from_slice(input, str_byte_len(input));
    if (!to) to = "";
    size_t from_len = strlen(from);
    size_t to_len = strlen(to);
    size_t in_len = str_byte_len(input);

    // Count first so the result is a single allocation of the exact size.
    size_t count = 0;
    const char *scan = input;
    while ((scan = strstr(scan, from)) != NULL) {
        count++;
        scan += from_len;
    }
    if (count == 0) return rt_managed_from_slice(input, in_len);

    size_t out_len = in_len + count * to_len - count * from_len;
    char *out = rt_managed_alloc(out_len);
    if (!out) return rt_managed_from_slice("", 0);

    // Walk the input once. `cursor` only advances past matches in the original
    // string, so an inserted replacement is never rescanned: replacing "a"
    // with "aa" terminates.
    const char *cursor = input;
    char *dst = out;
    const char *pos = NULL;
    while ((pos = strstr(cursor, from)) != NULL) {
        size_t chunk = (size_t)(pos - cursor);
        memcpy(dst, cursor, chunk);
        dst += chunk;
        memcpy(dst, to, to_len);
        dst += to_len;
        cursor = pos + from_len;
    }
    size_t tail = in_len - (size_t)(cursor - input);
    memcpy(dst, cursor, tail);
    dst += tail;
    *dst = '\0';
    return out;
}

char *rt_strings_replace_first(const char *input, const char *from, const char *to) {
    if (!input || !from || !*from) return rt_managed_from_slice(input ? input : "", input ? str_byte_len(input) : 0);
    if (!to) to = "";
    const char *pos = strstr(input, from);
    if (!pos) return rt_managed_from_slice(input, str_byte_len(input));
    size_t prefix = (size_t)(pos - input);
    size_t from_len = strlen(from);
    size_t to_len = strlen(to);
    size_t suffix = str_byte_len(pos + from_len);
    char *out = rt_managed_alloc(prefix + to_len + suffix);
    if (!out) return rt_managed_from_slice("", 0);
    memcpy(out, input, prefix);
    memcpy(out + prefix, to, to_len);
    memcpy(out + prefix + to_len, pos + from_len, suffix);
    out[prefix + to_len + suffix] = '\0';
    return out;
}

int64_t rt_strings_starts_with(const char *str, const char *prefix) {
    if (!str || !prefix) return 0;
    size_t slen = str_byte_len(str), plen = strlen(prefix);
    if (plen > slen) return 0;
    return strncmp(str, prefix, plen) == 0 ? 1 : 0;
}

int64_t rt_strings_ends_with(const char *str, const char *suffix) {
    if (!str || !suffix) return 0;
    size_t slen = str_byte_len(str), suflen = strlen(suffix);
    if (suflen > slen) return 0;
    return strcmp(str + slen - suflen, suffix) == 0 ? 1 : 0;
}

char *rt_strings_substr(const char *input, int64_t start, int64_t length) {
    if (!input) return rt_managed_from_slice("", 0);
    size_t len = str_byte_len(input);
    if (start < 0) start = 0;
    if ((size_t)start >= len || length <= 0) return rt_managed_from_slice("", 0);
    int64_t avail = (int64_t)(len - (size_t)start);
    if (length > avail) length = avail;
    return rt_managed_from_slice(input + start, (size_t)length);
}

static char *pad_core(const char *input, int64_t width, const char *pad, int left_pad) {
    if (!input) input = "";
    if (!pad) pad = " ";
    size_t ilen = str_byte_len(input);
    size_t plen = strlen(pad);
    if (plen == 0 || (int64_t)ilen >= width) return rt_managed_from_slice(input, ilen);
    size_t pad_total = (size_t)(width - (int64_t)ilen);
    size_t repeats = pad_total / plen + 1;
    if (repeats > SIZE_MAX / plen) return rt_managed_from_slice(input, ilen);
    size_t buf_len = repeats * plen;
    if (buf_len > (size_t)INT64_MAX) return rt_managed_from_slice(input, ilen);
    char *pad_buf = (char *)rt_malloc((int64_t)buf_len);
    if (!pad_buf) return rt_managed_from_slice(input, ilen);
    for (size_t i = 0; i < repeats; i++) memcpy(pad_buf + i * plen, pad, plen);
    size_t result_len = (size_t)width;
    char *out = rt_managed_alloc(result_len);
    if (!out) { free(pad_buf); return rt_managed_from_slice("", 0); }
    if (left_pad) {
        memcpy(out, pad_buf, pad_total);
        memcpy(out + pad_total, input, ilen);
    } else {
        memcpy(out, input, ilen);
        memcpy(out + ilen, pad_buf, pad_total);
    }
    out[result_len] = '\0';
    free(pad_buf);
    return out;
}

char *rt_strings_pad_left(const char *input, int64_t width, const char *pad) {
    return pad_core(input, width, pad, 1);
}

char *rt_strings_pad_right(const char *input, int64_t width, const char *pad) {
    return pad_core(input, width, pad, 0);
}

char *rt_strings_trim(const char *input) {
    if (!input) return rt_managed_from_slice("", 0);
    size_t len = str_byte_len(input);
    if (len == 0) return rt_managed_from_slice("", 0);
    const char *start = input;
    const char *end = input + len - 1;
    while (start <= end && (unsigned char)*start <= ' ') start++;
    while (end >= start && (unsigned char)*end <= ' ') end--;
    if (start > end) return rt_managed_from_slice("", 0);
    return rt_managed_from_slice(start, (size_t)(end - start + 1));
}

char *rt_strings_split_list(const char *input, const char *delimiter) {
    if (input == NULL || delimiter == NULL) return (char *)rt_list_create(0, 8);
    size_t delim_len = strlen(delimiter);
    size_t input_len = str_byte_len(input);
    if (delim_len == 0) {
        void *list = rt_list_create(1, 8);
        if (!list) return NULL;
        char *copy = rt_managed_from_cstr(input);
        // The copy belongs to the list: the list gives it back when it dies.
        if (copy) list = rt_list_push_ptr_owned(list, copy);
        return (char *)list;
    }
    size_t count = 1;
    const char *cursor = input;
    const char *match;
    while ((match = strstr(cursor, delimiter)) != NULL) { count++; cursor = match + delim_len; }
    void *list = rt_list_create((int64_t)count, 8);
    if (!list) return NULL;
    const char *seg_start = input;
    cursor = input;
    while ((match = strstr(cursor, delimiter)) != NULL) {
        size_t seg_len = (size_t)(match - seg_start);
        char *copy = rt_managed_from_slice(seg_start, seg_len);
        if (copy) list = rt_list_push_ptr_owned(list, copy);
        seg_start = match + delim_len;
        cursor = seg_start;
    }
    size_t tail_len = input_len - (size_t)(seg_start - input);
    char *tail = rt_managed_from_slice(seg_start, tail_len);
    if (tail) list = rt_list_push_ptr_owned(list, tail);
    return (char *)list;
}

char *rt_strings_join(char **parts, int64_t count, const char *delimiter) {
    if (!parts || count == 0) return rt_managed_from_slice("", 0);
    if (!delimiter) delimiter = "";
    size_t dlen = strlen(delimiter);
    size_t total = 0;
    for (int64_t i = 0; i < count; i++) {
        if (parts[i]) total += str_byte_len(parts[i]);
    }
    total += dlen * (size_t)(count - 1);
    char *out = rt_managed_alloc(total);
    if (!out) return rt_managed_from_slice("", 0);
    size_t pos = 0;
    for (int64_t i = 0; i < count; i++) {
        if (i > 0 && dlen > 0) { memcpy(out + pos, delimiter, dlen); pos += dlen; }
        if (parts[i]) {
            size_t plen = str_byte_len(parts[i]);
            memcpy(out + pos, parts[i], plen);
            pos += plen;
        }
    }
    out[pos] = '\0';
    return out;
}

int64_t rt_string_to_i64(const char *value) {
    if (!value) return 0;
    // `strings::to::i64` documents atoll semantics: optional leading
    // whitespace, an optional sign, then digits until the first non-digit.
    // The digits are accumulated here instead of through strtoll, which has
    // to probe the locale and the base of the number on every call. On
    // overflow the answer saturates at the limits of i64, as strtoll does.
    const char *p = value;
    while (*p == ' ' || *p == '\t' || *p == '\n' || *p == '\r' || *p == '\v' || *p == '\f') p++;
    int neg = 0;
    if (*p == '-') { neg = 1; p++; }
    else if (*p == '+') { p++; }
    if (*p < '0' || *p > '9') return 0;

    // INT64_MAX has 19 digits and INT64_MAX + 1 has the same cutoff with a
    // last digit of 8. Spelling both out keeps a 64-bit division out of
    // every parse; the cutoff is the first 18 digits of the limit.
    uint64_t cutoff = 922337203685477580ULL;
    unsigned last = neg ? 8U : 7U;
    uint64_t acc = 0;
    int overflow = 0;
    while (*p >= '0' && *p <= '9') {
        unsigned digit = (unsigned)(*p - '0');
        if (!overflow) {
            if (acc > cutoff || (acc == cutoff && digit > last)) overflow = 1;
            else acc = acc * 10 + digit;
        }
        p++;
    }
    if (overflow) return neg ? INT64_MIN : INT64_MAX;
    if (neg) {
        if (acc == (uint64_t)INT64_MAX + 1) return INT64_MIN;
        return -(int64_t)acc;
    }
    return (int64_t)acc;
}

int64_t rt_f64_to_i64(double value) {
    return (int64_t)value;
}

void *rt_get_args(int argc, char **argv) {
    void *list = rt_list_create(argc > 0 ? argc : 4, 8);
    for (int i = 0; i < argc; i++) {
        char *copy = rt_strdup_raw(argv[i]);
        list = rt_list_push_ptr(list, copy);
    }
    return list;
}

// The arguments of the program itself.
//
// The entry point captured argc/argv before the user code ran, so this is the
// command line the program was started with — even when /proc is not mounted
// and even when the program was started by another program. A program that
// was not started through the generated entry point (a shared library loaded
// by a host) has no capture, and the answer is an empty list.
void *rt_process_args(void) {
    int argc = (int)rt_startup_argc();
    char **argv = rt_startup_argv();
    if (!argv || argc <= 0) {
        return rt_list_create(4, 8);
    }
    return rt_get_args(argc, argv);
}

char **rt_build_argv(const char *cmd, void *args_vec, int64_t *argc_out) {
    if (!cmd || !args_vec || !argc_out) return NULL;
    int64_t nargs = rt_lists_len(args_vec);
    if (nargs < 0 || nargs > (INT64_MAX / (int64_t)sizeof(char *)) - 2) return NULL;
    size_t argc = (size_t)nargs + 2;
    if (argc > SIZE_MAX / sizeof(char *)) return NULL;
    char **argv = (char **)rt_malloc((int64_t)(argc * sizeof(char *)));
    if (!argv) return NULL;
    memset(argv, 0, argc * sizeof(char *));
    argv[0] = rt_strdup_raw(cmd);
    if (!argv[0]) {
        free(argv);
        return NULL;
    }
    for (int64_t i = 0; i < nargs; i++) {
        argv[i + 1] = rt_strdup_raw(rt_vec_get_str(args_vec, i));
        if (!argv[i + 1]) {
            rt_free_argv(argv, i + 1);
            return NULL;
        }
    }
    argv[nargs + 1] = NULL;
    *argc_out = nargs + 1;
    return argv;
}

void rt_free_argv(char **argv, int64_t argc) {
    if (!argv) return;
    for (int64_t i = 0; i < argc; i++) {
        if (argv[i]) free(argv[i]);
    }
    free(argv);
}

char *rt_cpu_elapsed_ms_str(int64_t start_ms) {
    int64_t ms = rt_cpu_time_ms() - start_ms;
    return rt_managed_printf_i64("%lld", (long long)ms);
}

int64_t rt_strings_index_of(const char *s, const char *sub) {
    if (!s || !sub) return -1;
    if (*sub == '\0') return 0;
    const char *pos = strstr(s, sub);
    if (!pos) return -1;
    return (int64_t)(pos - s);
}

// Search from a byte offset. The previous public surface only exposed the
// first match, so a caller scanning a long string had to slice the rest with
// `substr` on every hit: that copies the entire remaining tail and turns a
// linear scan into O(n^2) work. This is the primitive the C and Rust legs of
// the string_scan kernel already use (`strstr(found + 1, ...)`,
// `haystack[pos..].find(...)`), expressed without allocating.
int64_t rt_strings_index_of_from(const char *s, const char *sub, int64_t start) {
    if (!s || !sub) return -1;
    size_t len = str_byte_len(s);
    if (start < 0) start = 0;
    if ((size_t)start > len) return -1;
    if (*sub == '\0') return start;
    const char *pos = strstr(s + start, sub);
    if (!pos) return -1;
    return (int64_t)(pos - s);
}

char *rt_strings_to_upper(const char *s) { return rt_string_to_upper(s); }
char *rt_strings_to_lower(const char *s) { return rt_string_to_lower(s); }
char *rt_strings_strip(const char *s) { return rt_strings_trim(s); }

void *rt_strings_split(const char *s, const char *sep) {
    void *list = rt_list_create(8, 8);
    // Every piece is a copy the runtime made for the list, and the list owns
    // it: a copy that the list counted a reference for was never given back,
    // and the piece stayed in the arena until the program ended.
    if (!s || !sep || !*sep) { list = rt_list_push_ptr_owned(list, rt_managed_from_slice(s ? s : "", s ? str_byte_len(s) : 0)); return list; }
    size_t sep_len = strlen(sep);
    size_t s_len = str_byte_len(s);
    const char *p = s;
    while (*p) {
        const char *found = strstr(p, sep);
        if (!found) {
            list = rt_list_push_ptr_owned(list, rt_managed_from_slice(p, s_len - (p - s)));
            break;
        }
        list = rt_list_push_ptr_owned(list, rt_managed_from_slice(p, found - p));
        p = found + sep_len;
    }
    if (s_len >= sep_len && memcmp(s + s_len - sep_len, sep, sep_len) == 0) {
        list = rt_list_push_ptr_owned(list, rt_managed_from_slice("", 0));
    }
    return list;
}

char *rt_strings_join_list(void *parts, const char *sep) {
    int64_t count = rt_list_len(parts);
    size_t dlen = sep ? strlen(sep) : 0;
    size_t total = 0;
    for (int64_t i = 0; i < count; i++) {
        char *s = rt_list_get_ptr(parts, i);
        if (s) total += str_byte_len(s);
    }
    total += dlen * (count > 0 ? count - 1 : 0);
    char *out = rt_managed_alloc(total);
    if (!out) return rt_managed_from_slice("", 0);
    size_t pos = 0;
    for (int64_t i = 0; i < count; i++) {
        if (i > 0 && dlen > 0) { memcpy(out + pos, sep, dlen); pos += dlen; }
        char *s = rt_list_get_ptr(parts, i);
        if (s) {
            size_t slen = str_byte_len(s);
            memcpy(out + pos, s, slen);
            pos += slen;
        }
    }
    out[pos] = '\0';
    return out;
}
