#include "runtime.h"

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/*
 * Legacy minimal-tier string operations. Host allocation goes through PAL.
 */

static void *minimal_allocate(size_t size) {
    if (size > (size_t)INT64_MAX) return NULL;
    return rt_malloc((int64_t)size);
}

static void *minimal_reallocate(void *pointer, size_t size) {
    if (size > (size_t)INT64_MAX) return NULL;
    return rt_realloc(pointer, (int64_t)size);
}

static void minimal_release(void *pointer) {
    free(pointer);
}

static char *minimal_duplicate(const char *value) {
    size_t length = strlen(value) + 1;
    char *copy = (char *)minimal_allocate(length);
    if (copy) memcpy(copy, value, length);
    return copy;
}

char *rt_string_copy(const char *value) {
    if (!value) return NULL;
    size_t len = strlen(value);
    char *copy = (char *)minimal_allocate(len + 1);
    if (!copy) return NULL;
    memcpy(copy, value, len + 1);
    return copy;
}

char *rt_string_concat(const char *left, const char *right) {
    if (!left) left = "";
    if (!right) right = "";
    size_t ll = strlen(left);
    size_t rl = strlen(right);
    char *result = (char *)minimal_allocate(ll + rl + 1);
    if (!result) return NULL;
    memcpy(result, left, ll);
    memcpy(result + ll, right, rl + 1);
    return result;
}

int64_t rt_strings_char_at(const char *s, int64_t index) {
    if (!s || index < 0) return -1;
    size_t len = strlen(s);
    if ((size_t)index >= len) return -1;
    return (int64_t)(unsigned char)s[index];
}

// Binary-safe counterpart to char_at. The managed-minimal allocator preserves
// the explicit byte length even when the byte itself is zero.
char *rt_str_from_byte(int64_t byte_value) {
    unsigned char byte = (unsigned char)(byte_value & 0xff);
    return rt_managed_from_slice((const char *)&byte, 1);
}

char *rt_strings_repeat(const char *input, int64_t count) {
    if (!input || count <= 0) return minimal_duplicate("");
    size_t len = strlen(input);
    if (len == 0) return minimal_duplicate("");
    size_t total = len * (size_t)count;
    char *result = (char *)minimal_allocate(total + 1);
    if (!result) return NULL;
    char *p = result;
    for (int64_t i = 0; i < count; i++) {
        memcpy(p, input, len);
        p += len;
    }
    *p = '\0';
    return result;
}

char *rt_string_append_owned(char *value, const char *suffix) {
    if (!value) return rt_string_copy(suffix);
    if (!suffix) return value;
    size_t vl = strlen(value);
    size_t sl = strlen(suffix);
    char *new_val = (char *)minimal_reallocate(value, vl + sl + 1);
    if (!new_val) return value;
    memcpy(new_val + vl, suffix, sl + 1);
    return new_val;
}

char *rt_i64_to_string(int64_t value) {
    return rt_managed_printf_i64("%lld", (long long)value);
}

char *rt_bool_to_string(int64_t value) {
    return rt_managed_from_slice(value ? "true" : "false", value ? 4 : 5);
}

char *rt_f64_to_string(double value) {
    // The text of a number keeps every digit of the number: `%g` has six
    // significant digits, and the rest of the number was lost.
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
            buf[n++] = '0' + (int)(u % 10);
            u /= 10;
        }
    }
    if (neg) buf[n++] = '-';
    buf[n] = '\0';
    for (int i = 0; i < n / 2; i++) {
        char tmp = buf[i];
        buf[i] = buf[n - 1 - i];
        buf[n - 1 - i] = tmp;
    }
    return rt_string_copy(buf);
}

char *rt_u128_to_string(u128_t value) {
    char buf[48];
    int n = 0;
    if (value == 0) {
        buf[n++] = '0';
    } else {
        while (value > 0) {
            buf[n++] = '0' + (int)(value % 10);
            value /= 10;
        }
    }
    buf[n] = '\0';
    for (int i = 0; i < n / 2; i++) {
        char tmp = buf[i];
        buf[i] = buf[n - 1 - i];
        buf[n - 1 - i] = tmp;
    }
    return rt_string_copy(buf);
}

char *rt_string_to_upper(const char *value) {
    if (!value) return NULL;
    size_t len = strlen(value);
    char *result = (char *)minimal_allocate(len + 1);
    if (!result) return NULL;
    for (size_t i = 0; i < len; i++) {
        char c = value[i];
        result[i] = (c >= 'a' && c <= 'z') ? c - 32 : c;
    }
    result[len] = '\0';
    return result;
}

char *rt_string_to_lower(const char *value) {
    if (!value) return NULL;
    size_t len = strlen(value);
    char *result = (char *)minimal_allocate(len + 1);
    if (!result) return NULL;
    for (size_t i = 0; i < len; i++) {
        char c = value[i];
        result[i] = (c >= 'A' && c <= 'Z') ? c + 32 : c;
    }
    result[len] = '\0';
    return result;
}

int64_t rt_strings_contains(const char *input, const char *needle) {
    if (!input || !needle) return 0;
    return strstr(input, needle) ? 1 : 0;
}

char *rt_strings_replace(const char *input, const char *from, const char *to) {
    if (!input || !from || !to || strlen(from) == 0) return rt_string_copy(input);
    size_t from_len = strlen(from);
    size_t to_len = strlen(to);
    size_t in_len = strlen(input);

    // Count the matches first, so the result is one allocation of the exact
    // size. The buffer used to grow by doubling itself, and a replacement
    // that was longer than the buffer was copied past the end of it: the
    // replacement of "a" with a hundred bytes wrote a hundred bytes into a
    // four byte allocation.
    size_t count = 0;
    const char *scan = input;
    while ((scan = strstr(scan, from)) != NULL) {
        count++;
        scan += from_len;
    }
    if (count == 0) return rt_string_copy(input);

    if (to_len > 0 && count > ((size_t)-1 - in_len) / to_len) return NULL;
    size_t out_len = in_len + count * to_len - count * from_len;
    char *result = (char *)minimal_allocate(out_len + 1);
    if (!result) return NULL;

    // The cursor only advances past the matches of the original string, so an
    // inserted replacement is never scanned again: the replacement of "a"
    // with "aa" terminates.
    const char *cursor = input;
    char *dst = result;
    const char *pos = NULL;
    while ((pos = strstr(cursor, from)) != NULL) {
        size_t chunk = (size_t)(pos - cursor);
        memcpy(dst, cursor, chunk);
        dst += chunk;
        memcpy(dst, to, to_len);
        dst += to_len;
        cursor = pos + from_len;
    }
    memcpy(dst, cursor, strlen(cursor) + 1);
    return result;
}

char *rt_strings_replace_first(const char *input, const char *from, const char *to) {
    if (!input || !from || !to || strlen(from) == 0) return rt_string_copy(input);
    const char *found = strstr(input, from);
    if (!found) return rt_string_copy(input);
    size_t prefix_len = found - input;
    size_t from_len = strlen(from);
    size_t to_len = strlen(to);
    size_t suffix_len = strlen(found + from_len);
    size_t total = prefix_len + to_len + suffix_len;
    char *result = (char *)minimal_allocate(total + 1);
    if (!result) return NULL;
    memcpy(result, input, prefix_len);
    memcpy(result + prefix_len, to, to_len);
    memcpy(result + prefix_len + to_len, found + from_len, suffix_len + 1);
    return result;
}

int64_t rt_strings_starts_with(const char *str, const char *prefix) {
    if (!str || !prefix) return 0;
    size_t prefix_len = strlen(prefix);
    if (strlen(str) < prefix_len) return 0;
    return strncmp(str, prefix, prefix_len) == 0 ? 1 : 0;
}

int64_t rt_strings_ends_with(const char *str, const char *suffix) {
    if (!str || !suffix) return 0;
    size_t str_len = strlen(str);
    size_t suffix_len = strlen(suffix);
    if (str_len < suffix_len) return 0;
    return strcmp(str + str_len - suffix_len, suffix) == 0 ? 1 : 0;
}

char *rt_strings_substr(const char *input, int64_t start, int64_t length) {
    if (!input || start < 0 || length < 0) return minimal_duplicate("");
    size_t len = strlen(input);
    if ((size_t)start >= len) return minimal_duplicate("");
    size_t end = (size_t)start + (size_t)length;
    if (end > len) end = len;
    size_t sub_len = end - (size_t)start;
    char *result = (char *)minimal_allocate(sub_len + 1);
    if (!result) return NULL;
    memcpy(result, input + start, sub_len);
    result[sub_len] = '\0';
    return result;
}

char *rt_strings_pad_left(const char *input, int64_t width, const char *pad) {
    if (!input) input = "";
    if (!pad) pad = " ";
    int64_t len = rt_strings_len(input);
    if (len >= width) return rt_string_copy(input);
    int64_t pad_count = width - len;
    size_t pad_len = strlen(pad);
    if (pad_len == 0) return rt_string_copy(input);
    size_t total_pad = (size_t)pad_count * pad_len;
    char *result = (char *)minimal_allocate(total_pad + (size_t)len + 1);
    if (!result) return NULL;
    char *p = result;
    for (int64_t i = 0; i < pad_count; i++) {
        memcpy(p, pad, pad_len);
        p += pad_len;
    }
    memcpy(p, input, len + 1);
    return result;
}

char *rt_strings_pad_right(const char *input, int64_t width, const char *pad) {
    if (!input) input = "";
    if (!pad) pad = " ";
    int64_t len = rt_strings_len(input);
    if (len >= width) return rt_string_copy(input);
    int64_t pad_count = width - len;
    size_t pad_len = strlen(pad);
    if (pad_len == 0) return rt_string_copy(input);
    size_t total_pad = (size_t)pad_count * pad_len;
    char *result = (char *)minimal_allocate((size_t)len + total_pad + 1);
    if (!result) return NULL;
    memcpy(result, input, len);
    char *p = result + len;
    for (int64_t i = 0; i < pad_count; i++) {
        memcpy(p, pad, pad_len);
        p += pad_len;
    }
    *p = '\0';
    return result;
}

char *rt_strings_trim(const char *input) {
    if (!input) return minimal_duplicate("");
    size_t len = strlen(input);
    size_t start = 0;
    while (start < len && (input[start] == ' ' || input[start] == '\t' || input[start] == '\n' || input[start] == '\r')) start++;
    size_t end = len;
    while (end > start && (input[end - 1] == ' ' || input[end - 1] == '\t' || input[end - 1] == '\n' || input[end - 1] == '\r')) end--;
    return rt_strings_substr(input, (int64_t)start, (int64_t)(end - start));
}

char *rt_strings_split_list(const char *input, const char *delimiter) {
    (void)delimiter;
    return rt_string_copy(input);
}

char *rt_strings_join(char **parts, int64_t count, const char *delimiter) {
    if (!parts || count <= 0) return minimal_duplicate("");
    if (!delimiter) delimiter = "";
    size_t total = 0;
    for (int64_t i = 0; i < count; i++) {
        if (parts[i]) total += strlen(parts[i]);
    }
    size_t delim_len = strlen(delimiter);
    total += (size_t)(count - 1) * delim_len;
    char *result = (char *)minimal_allocate(total + 1);
    if (!result) return NULL;
    char *p = result;
    for (int64_t i = 0; i < count; i++) {
        if (parts[i]) {
            size_t len = strlen(parts[i]);
            memcpy(p, parts[i], len);
            p += len;
        }
        if (i < count - 1 && delim_len > 0) {
            memcpy(p, delimiter, delim_len);
            p += delim_len;
        }
    }
    *p = '\0';
    return result;
}

int64_t rt_string_to_i64(const char *value) {
    if (!value) return 0;
    return atoll(value);
}

int64_t rt_f64_to_i64(double value) {
    return (int64_t)value;
}

void rt_free_argv(char **argv, int64_t argc) {
    if (!argv) return;
    for (int64_t i = 0; i < argc; i++) {
        minimal_release(argv[i]);
    }
    minimal_release(argv);
}

int64_t rt_strings_index_of(const char *s, const char *sub) {
    if (!s || !sub) return -1;
    const char *found = strstr(s, sub);
    return found ? (int64_t)(found - s) : -1;
}

char *rt_strings_join_list(void *parts, const char *sep) {
    int64_t count = rt_list_len(parts);
    size_t dlen = sep ? strlen(sep) : 0;
    size_t total = 0;
    for (int64_t i = 0; i < count; i++) {
        char *s = rt_list_get_ptr(parts, i);
        if (s) total += strlen(s);
    }
    total += dlen * (count > 0 ? count - 1 : 0);
    char *out = rt_managed_alloc(total);
    if (!out) return rt_managed_from_slice("", 0);
    size_t pos = 0;
    for (int64_t i = 0; i < count; i++) {
        if (i > 0 && dlen > 0) { memcpy(out + pos, sep, dlen); pos += dlen; }
        char *s = rt_list_get_ptr(parts, i);
        if (s) {
            size_t slen = strlen(s);
            memcpy(out + pos, s, slen);
            pos += slen;
        }
    }
    out[pos] = '\0';
    return out;
}

/* Time formatting moved to core/time.c and uses the PAL monotonic clock.
 * CPU-time formatting remains outside this minimal string implementation.
 */
