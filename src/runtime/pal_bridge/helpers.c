// helpers.c — File I/O and byte-access utilities used by kioto.
// Extracted from the former crypto.c to keep crypto builtins out of avenys.

#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <limits.h>
#include <pthread.h>
#include "runtime.h"
#include "pal.h"
#include "pal_crypto.h"

#if PAL_ALLOW_LEGACY_SHELL
extern const char *pal_proc_capture_output(const char *cmd);
#endif

// Open an absolute or sandbox-relative path through a root capability. For
// absolute paths, anchor the handle at the path's parent and open only its
// basename. For relative paths, use the configured sandbox root directly.
static pal_file_t rt_open_sandboxed_file(const char *path, pal_open_flags flags) {
    if (!path || !pal_sbx_permit_or_error(path)) return PAL_FILE_NULL;

    pal_root_t root = PAL_ROOT_NULL;
    const char *relative_path = path;
    char parent_path[PATH_MAX];
    if (path[0] == '/') {
        const char *separator = strrchr(path, '/');
        if (!separator || separator[1] == '\0') return PAL_FILE_NULL;
        size_t parent_length = separator == path ? 1 : (size_t)(separator - path);
        if (parent_length >= sizeof(parent_path)) return PAL_FILE_NULL;
        memcpy(parent_path, path, parent_length);
        parent_path[parent_length] = '\0';
        root = pal_root_open(parent_path);
        relative_path = separator + 1;
    } else {
        const char *sandbox_root = pal_sbx_get_root();
        if (!sandbox_root) return PAL_FILE_NULL;
        root = pal_root_open(sandbox_root);
    }

    if (root.index == PAL_ROOT_NULL.index &&
        root.generation == PAL_ROOT_NULL.generation) return PAL_FILE_NULL;
    pal_file_t file = pal_file_open(root, relative_path, flags);
    pal_root_close(root);
    return file;
}

static int rt_write_all(pal_file_t file, const void *data, int64_t length) {
    if (length < 0 || (!data && length > 0)) return 0;
    const unsigned char *bytes = (const unsigned char *)data;
    int64_t offset = 0;
    while (offset < length) {
        int64_t written = pal_file_write(file, bytes + offset, length - offset);
        if (written <= 0 || written > length - offset) return 0;
        offset += written;
    }
    return 1;
}

// Computes the RFC 6455 WebSocket accept value without pulling a web
// framework into the compiler runtime. The result is runtime-managed so a
// Mire-only log server can perform a standards-compliant upgrade handshake.
char *rt_websocket_accept(const char *client_key) {
    static const char alphabet[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    static const char guid[] = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
    uint8_t input[256];
    size_t key_len = client_key ? strlen(client_key) : 0;
    size_t guid_len = sizeof(guid) - 1;
    if (key_len + guid_len >= sizeof(input)) return rt_managed_from_cstr("");
    memcpy(input, client_key, key_len);
    memcpy(input + key_len, guid, guid_len);
    size_t length = key_len + guid_len;

    uint32_t h[5] = {0x67452301u, 0xEFCDAB89u, 0x98BADCFEu, 0x10325476u, 0xC3D2E1F0u};
    uint8_t block[128] = {0};
    memcpy(block, input, length);
    block[length] = 0x80;
    size_t padded = length + 1;
    while ((padded % 64) != 56) padded++;
    uint64_t bits = (uint64_t)length * 8u;
    for (int i = 0; i < 8; i++) block[padded + i] = (uint8_t)(bits >> (56 - i * 8));
    padded += 8;
    for (size_t offset = 0; offset < padded; offset += 64) {
        uint32_t w[80];
        for (int i = 0; i < 16; i++) {
            size_t p = offset + (size_t)i * 4;
            w[i] = ((uint32_t)block[p] << 24) | ((uint32_t)block[p + 1] << 16) |
                   ((uint32_t)block[p + 2] << 8) | block[p + 3];
        }
        for (int i = 16; i < 80; i++) {
            uint32_t v = w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16];
            w[i] = (v << 1) | (v >> 31);
        }
        uint32_t a = h[0], b = h[1], c = h[2], d = h[3], e = h[4];
        for (int i = 0; i < 80; i++) {
            uint32_t f, k;
            if (i < 20) { f = (b & c) | ((~b) & d); k = 0x5A827999u; }
            else if (i < 40) { f = b ^ c ^ d; k = 0x6ED9EBA1u; }
            else if (i < 60) { f = (b & c) | (b & d) | (c & d); k = 0x8F1BBCDCu; }
            else { f = b ^ c ^ d; k = 0xCA62C1D6u; }
            uint32_t rotated = (a << 5) | (a >> 27);
            uint32_t temp = rotated + f + e + k + w[i];
            e = d; d = c; c = (b << 30) | (b >> 2); b = a; a = temp;
        }
        h[0] += a; h[1] += b; h[2] += c; h[3] += d; h[4] += e;
    }
    uint8_t digest[20];
    for (int i = 0; i < 5; i++) {
        digest[i * 4] = (uint8_t)(h[i] >> 24);
        digest[i * 4 + 1] = (uint8_t)(h[i] >> 16);
        digest[i * 4 + 2] = (uint8_t)(h[i] >> 8);
        digest[i * 4 + 3] = (uint8_t)h[i];
    }
    char encoded[29];
    size_t out = 0;
    for (int i = 0; i < 20; i += 3) {
        uint32_t v = ((uint32_t)digest[i] << 16) |
                     ((uint32_t)(i + 1 < 20 ? digest[i + 1] : 0) << 8) |
                     (uint32_t)(i + 2 < 20 ? digest[i + 2] : 0);
        encoded[out++] = alphabet[(v >> 18) & 63];
        encoded[out++] = alphabet[(v >> 12) & 63];
        encoded[out++] = i + 1 < 20 ? alphabet[(v >> 6) & 63] : '=';
        encoded[out++] = i + 2 < 20 ? alphabet[v & 63] : '=';
    }
    encoded[out] = '\0';
    return rt_managed_from_cstr(encoded);
}

// Builds one unmasked server-to-client text frame. The live dashboard sends
// only the compact global count, so the 125-byte short-frame form is enough.
char *rt_websocket_text_frame(const char *payload) {
    if (!payload) return rt_managed_from_cstr("");
    size_t length = strlen(payload);
    if (length > 125) return rt_managed_from_cstr("");
    uint8_t frame[127];
    frame[0] = 0x81;
    frame[1] = (uint8_t)length;
    memcpy(frame + 2, payload, length);
    return rt_managed_from_slice((const char *)frame, length + 2);
}

/* Appends one already-formatted server event without exposing arbitrary file
 * reads or paths to the HTTP layer. The caller owns the fixed log location. */
int64_t rt_web_log_append(const char *path, const char *line) {
    if (!path || !line) return -1;
    pal_file_t file = rt_open_sandboxed_file(
        path, PAL_OPEN_WRITE | PAL_OPEN_CREATE | PAL_OPEN_APPEND);
    if (file.index == PAL_FILE_NULL.index &&
        file.generation == PAL_FILE_NULL.generation) return -1;
    size_t length = strlen(line);
    if (length > (size_t)INT64_MAX) {
        pal_file_close(file);
        return -1;
    }
    int written = rt_write_all(file, line, (int64_t)length) &&
                  rt_write_all(file, "\n", 1);
    pal_file_close(file);
    return written ? 0 : -1;
}

// Raw byte access from a managed string.
int64_t rt_crypto_byte_at(const char *s, int64_t i) {
    if (!s || i < 0) return 0;
    return (int64_t)(unsigned char)s[i];
}

/* Hash helpers are runtime-owned so Kioto, Owl and ordinary Mire programs
 * share one vetted libsodium implementation. The returned strings are owned
 * by the Mire runtime and use lowercase hexadecimal encoding. */
static char *rt_crypto_hex(const unsigned char *digest, size_t digest_len) {
    static const char hex[] = "0123456789abcdef";
    char encoded[129];
    if (!digest || digest_len > 64) return rt_managed_from_cstr("");
    for (size_t i = 0; i < digest_len; i++) {
        encoded[i * 2] = hex[digest[i] >> 4];
        encoded[i * 2 + 1] = hex[digest[i] & 0x0f];
    }
    encoded[digest_len * 2] = '\0';
    return rt_managed_from_cstr(encoded);
}

char *rt_crypto_sha256_hex(const char *s) {
    unsigned char digest[PAL_CRYPTO_SHA256_BYTES];
    if (!s || pal_crypto_sha256((const unsigned char *)s, strlen(s), digest) != PAL_ERR_OK)
        return rt_managed_from_cstr("");
    return rt_crypto_hex(digest, sizeof(digest));
}

char *rt_crypto_sha512_hex(const char *s) {
    unsigned char digest[PAL_CRYPTO_SHA512_BYTES];
    if (!s || pal_crypto_sha512((const unsigned char *)s, strlen(s), digest) != PAL_ERR_OK)
        return rt_managed_from_cstr("");
    return rt_crypto_hex(digest, sizeof(digest));
}

// Reads a whole file as raw bytes (binary-safe, embedded NULs preserved).
// On success returns a PAL-allocated buffer and stores the byte count in *out_len;
// the caller owns the buffer. Returns NULL on any failure.
static unsigned char *rt_read_file_raw(const char *path, size_t *out_len) {
    if (!path) {
        (void)pal_sbx_permit_or_error(path);
        return NULL;
    }
    if (!out_len) return NULL;
    pal_file_t file = rt_open_sandboxed_file(path, PAL_OPEN_READ);
    if (file.index == PAL_FILE_NULL.index &&
        file.generation == PAL_FILE_NULL.generation) return NULL;
    int64_t signed_length = pal_file_size(file);
    if (signed_length < 0 || signed_length >= INT64_MAX ||
        (uint64_t)signed_length + 1 > SIZE_MAX) {
        pal_file_close(file);
        return NULL;
    }
    size_t length = (size_t)signed_length;
    unsigned char *buffer = (unsigned char *)pal_alloc((int64_t)length + 1);
    if (!buffer) {
        pal_file_close(file);
        return NULL;
    }
    size_t offset = 0;
    while (offset < length) {
        int64_t remaining = (int64_t)(length - offset);
        int64_t received = pal_file_read(file, buffer + offset, remaining);
        if (received <= 0 || received > remaining) {
            pal_free(buffer);
            pal_file_close(file);
            return NULL;
        }
        offset += (size_t)received;
    }
    buffer[length] = '\0';
    pal_file_close(file);
    *out_len = length;
    return buffer;
}

char *rt_crypto_sha256_file_hex(const char *path) {
    size_t length = 0;
    unsigned char *data = rt_read_file_raw(path, &length);
    if (!data) return rt_managed_from_cstr("");
    unsigned char digest[PAL_CRYPTO_SHA256_BYTES];
    pal_error_code_t rc = pal_crypto_sha256(data, length, digest);
    pal_free(data);
    if (rc != PAL_ERR_OK) return rt_managed_from_cstr("");
    return rt_crypto_hex(digest, sizeof(digest));
}

char *rt_crypto_sha512_file_hex(const char *path) {
    size_t length = 0;
    unsigned char *data = rt_read_file_raw(path, &length);
    if (!data) return rt_managed_from_cstr("");
    unsigned char digest[PAL_CRYPTO_SHA512_BYTES];
    pal_error_code_t rc = pal_crypto_sha512(data, length, digest);
    pal_free(data);
    if (rc != PAL_ERR_OK) return rt_managed_from_cstr("");
    return rt_crypto_hex(digest, sizeof(digest));
}

// ── Base64 (shared by kioto's crypto bindings) ──────────────────────────────
static const char rt_b64_alphabet[] =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

static char *rt_base64_encode(const unsigned char *data, size_t length) {
    if (!data) return rt_managed_from_cstr("");
    if (length > SIZE_MAX - 2) return rt_managed_from_cstr("");
    size_t groups = (length + 2) / 3;
    if (groups > ((size_t)INT64_MAX - 1) / 4)
        return rt_managed_from_cstr("");
    size_t out_len = 4 * groups;
    char *out = (char *)pal_alloc((int64_t)(out_len + 1));
    if (!out) return rt_managed_from_cstr("");
    size_t i = 0, j = 0;
    while (i + 3 <= length) {
        unsigned int triple = ((unsigned int)data[i] << 16) |
                              ((unsigned int)data[i + 1] << 8) |
                              (unsigned int)data[i + 2];
        out[j++] = rt_b64_alphabet[(triple >> 18) & 0x3F];
        out[j++] = rt_b64_alphabet[(triple >> 12) & 0x3F];
        out[j++] = rt_b64_alphabet[(triple >> 6) & 0x3F];
        out[j++] = rt_b64_alphabet[triple & 0x3F];
        i += 3;
    }
    size_t rem = length - i;
    if (rem == 1) {
        unsigned int triple = (unsigned int)data[i] << 16;
        out[j++] = rt_b64_alphabet[(triple >> 18) & 0x3F];
        out[j++] = rt_b64_alphabet[(triple >> 12) & 0x3F];
        out[j++] = '=';
        out[j++] = '=';
    } else if (rem == 2) {
        unsigned int triple = ((unsigned int)data[i] << 16) |
                              ((unsigned int)data[i + 1] << 8);
        out[j++] = rt_b64_alphabet[(triple >> 18) & 0x3F];
        out[j++] = rt_b64_alphabet[(triple >> 12) & 0x3F];
        out[j++] = rt_b64_alphabet[(triple >> 6) & 0x3F];
        out[j++] = '=';
    }
    out[j] = '\0';
    char *managed = rt_managed_from_cstr(out);
    pal_free(out);
    return managed;
}

static int rt_b64_value(int c) {
    if (c >= 'A' && c <= 'Z') return c - 'A';
    if (c >= 'a' && c <= 'z') return c - 'a' + 26;
    if (c >= '0' && c <= '9') return c - '0' + 52;
    if (c == '+') return 62;
    if (c == '/') return 63;
    return -1;
}

// Decodes base64 text into a PAL-owned byte buffer (caller releases). Whitespace is
// ignored; padding is honoured. Returns NULL on malformed input.
static unsigned char *rt_base64_decode(const char *s, size_t s_len, size_t *out_len) {
    if (!s) return NULL;
    size_t groups = s_len / 4;
    if (groups > ((size_t)INT64_MAX / 3) - 2) return NULL;
    size_t allocation_size = (groups + 2) * 3;
    unsigned char *out = (unsigned char *)pal_alloc((int64_t)allocation_size);
    if (!out) return NULL;
    int accum = 0, bits = 0;
    size_t n = 0;
    for (size_t i = 0; i < s_len; i++) {
        int c = (unsigned char)s[i];
        if (c == '=' || c == '\n' || c == '\r' || c == ' ' || c == '\t') continue;
        int v = rt_b64_value(c);
        if (v < 0) { pal_free(out); return NULL; }
        accum = (accum << 6) | v;
        bits += 6;
        if (bits >= 8) {
            bits -= 8;
            out[n++] = (unsigned char)((accum >> bits) & 0xFF);
        }
    }
    *out_len = n;
    return out;
}

char *rt_crypto_base64_file(const char *path) {
    size_t length = 0;
    unsigned char *data = rt_read_file_raw(path, &length);
    if (!data) return rt_managed_from_cstr("");
    char *out = rt_base64_encode(data, length);
    pal_free(data);
    return out;
}

bool rt_crypto_ed25519_verify_b64(const char *pubkey_b64, const char *data_file,
                                  const char *sig_b64) {
    size_t pk_len = 0, sg_len = 0, data_len = 0;
    unsigned char *pk = rt_base64_decode(pubkey_b64, pubkey_b64 ? strlen(pubkey_b64) : 0, &pk_len);
    unsigned char *sg = rt_base64_decode(sig_b64, sig_b64 ? strlen(sig_b64) : 0, &sg_len);
    unsigned char *data = rt_read_file_raw(data_file, &data_len);
    bool ok = false;
    if (pk && sg && data &&
        pk_len == PAL_CRYPTO_ED25519_PUBLICKEYBYTES &&
        sg_len == PAL_CRYPTO_ED25519_BYTES) {
        ok = pal_crypto_ed25519_verify(data, data_len, sg, sg_len, pk) == PAL_ERR_OK;
    }
    pal_free(pk);
    pal_free(sg);
    pal_free(data);
    return ok;
}

bool rt_crypto_ed25519_verify_file(const char *pubkey_b64, const char *data_file,
                                   const char *sig_file) {
    size_t pk_len = 0, sg_len = 0, data_len = 0;
    unsigned char *pk = rt_base64_decode(pubkey_b64, pubkey_b64 ? strlen(pubkey_b64) : 0, &pk_len);
    unsigned char *sg = rt_read_file_raw(sig_file, &sg_len);
    unsigned char *data = rt_read_file_raw(data_file, &data_len);
    bool ok = false;
    if (pk && sg && data &&
        pk_len == PAL_CRYPTO_ED25519_PUBLICKEYBYTES &&
        sg_len == PAL_CRYPTO_ED25519_BYTES) {
        ok = pal_crypto_ed25519_verify(data, data_len, sg, sg_len, pk) == PAL_ERR_OK;
    }
    pal_free(pk);
    pal_free(sg);
    pal_free(data);
    return ok;
}

// Extracts the raw 32-byte Ed25519 public key from a PEM file and returns it
// base64-encoded. The SubjectPublicKeyInfo DER ends with the raw key, so the
// trailing 32 bytes are used. Returns "" on failure.
char *rt_crypto_ed25519_pubkey_raw_b64(const char *pem_path) {
    size_t pem_len = 0;
    unsigned char *pem = rt_read_file_raw(pem_path, &pem_len);
    if (!pem) return rt_managed_from_cstr("");
    if (pem_len >= (size_t)INT64_MAX) {
        pal_free(pem);
        return rt_managed_from_cstr("");
    }
    char *body = (char *)pal_alloc((int64_t)(pem_len + 1));
    if (!body) { pal_free(pem); return rt_managed_from_cstr(""); }
    size_t bn = 0;
    size_t i = 0;
    while (i < pem_len) {
        size_t start = i;
        while (i < pem_len && pem[i] != '\n') i++;
        size_t line_len = i - start;
        if (i < pem_len) i++;
        size_t s = start;
        while (s < start + line_len && (pem[s] == ' ' || pem[s] == '\r' || pem[s] == '\t')) s++;
        if (start + line_len - s >= 5 && pem[s] == '-' && pem[s + 1] == '-') continue;
        for (size_t k = s; k < start + line_len; k++) {
            if (pem[k] != '\r' && pem[k] != ' ' && pem[k] != '\t') body[bn++] = (char)pem[k];
        }
    }
    body[bn] = '\0';
    pal_free(pem);
    size_t der_len = 0;
    unsigned char *der = rt_base64_decode(body, bn, &der_len);
    pal_free(body);
    if (!der || der_len < PAL_CRYPTO_ED25519_PUBLICKEYBYTES) {
        pal_free(der);
        return rt_managed_from_cstr("");
    }
    unsigned char *raw = der + (der_len - PAL_CRYPTO_ED25519_PUBLICKEYBYTES);
    char *out = rt_base64_encode(raw, PAL_CRYPTO_ED25519_PUBLICKEYBYTES);
    pal_free(der);
    return out;
}

// Read an entire file as a managed string (binary-safe).
//
// Gated by the sandbox policy. This is the primitive fs::read is built on, so
// the check lives here rather than in the caller: gating the one function that
// opens files is what stops a new caller from being added later without one.
// A denied read returns NULL, which the managed wrapper turns into the empty
// string — the same shape as "file not found", with last_error() carrying the
// real reason.
char *rt_read_bytes(const char *path) {
    size_t length = 0;
    unsigned char *bytes = rt_read_file_raw(path, &length);
    if (!bytes) return NULL;
    if (length == 0) {
        pal_free(bytes);
        return NULL;
    }
    return (char *)bytes;
}

// Read an entire file and return it as a runtime-managed string.
// Does NOT use pal_fs_read_file (unsandboxed; and its returned pointer
// ownership is easy to get wrong across FFI). Reads through rt_read_bytes
// and copies into managed storage so the result is always runtime-owned.
char *rt_fs_read_bytes(const char *path) {
    if (!path) return rt_managed_from_cstr("");
    char *raw = rt_read_bytes(path);
    if (!raw) return rt_managed_from_cstr("");
    char *managed = rt_managed_from_cstr(raw);
    pal_free(raw);
    return managed;
}

// Decode a hex string and write the raw bytes to a file.
int rt_hex_to_file(const char *path, const char *hex) {
    if (!path || !hex) return 0;
    size_t hex_len = strlen(hex);
    size_t bin_len = hex_len / 2;
    if (bin_len > (size_t)INT64_MAX) return 0;
    char *bin = bin_len ? (char *)pal_alloc((int64_t)bin_len) : NULL;
    if (bin_len && !bin) return 0;
    for (size_t i = 0; i < bin_len; i++) {
        unsigned int byte;
        sscanf(hex + 2 * i, "%2x", &byte);
        bin[i] = (char)byte;
    }
    pal_file_t file = rt_open_sandboxed_file(
        path, PAL_OPEN_WRITE | PAL_OPEN_CREATE | PAL_OPEN_TRUNCATE);
    if (file.index == PAL_FILE_NULL.index &&
        file.generation == PAL_FILE_NULL.generation) {
        pal_free(bin);
        return 0;
    }
    int written = rt_write_all(file, bin, (int64_t)bin_len);
    pal_file_close(file);
    pal_free(bin);
    return written;
}

// Runs a command via PAL capture and returns the output as a managed string.
// Requires PAL_ALLOW_LEGACY_SHELL (see pal.h).
#if PAL_ALLOW_LEGACY_SHELL
char *rt_proc_capture_output(const char *cmd) {
    if (!cmd) return rt_managed_from_cstr("");
    const char *out = pal_proc_capture_output(cmd);
    if (!out) return rt_managed_from_cstr("");
    char *managed = rt_managed_from_cstr(out);
    pal_free((void *)out);
    return managed;
}
#endif

// Safe argv-based process execution with output capture (no shell). Process
// creation, output reads, and exit status all cross the PAL boundary.
static MIRE_TLS MIRE_TLS_MODEL int64_t g_last_proc_exit = -1;

static char *rt_proc_capture_with_options(const char *cmd, void *args_vec,
                                         const char *working_directory,
                                         int merge_stderr) {
    g_last_proc_exit = -1;
    if (!cmd || !args_vec) return rt_managed_from_cstr("");
    int64_t argc = 0;
    char **argv = rt_build_argv(cmd, args_vec, &argc);
    if (!argv) return rt_managed_from_cstr("");

    pal_spawn_flags flags = PAL_SPAWN_CAPTURE_STDOUT;
    if (merge_stderr) flags |= PAL_SPAWN_MERGE_STDERR;
    pal_process_t process = pal_proc_create_in_directory(
        (const char **)argv, working_directory, flags,
        PAL_CHANNEL_NULL, PAL_CHANNEL_NULL, PAL_CHANNEL_NULL);
    if (process.index == PAL_PROCESS_NULL.index &&
        process.generation == PAL_PROCESS_NULL.generation) {
        pal_error_code_t error = pal_last_error();
        g_last_proc_exit = working_directory && working_directory[0] != '\0' &&
                           (error == PAL_ERR_PERMISSION || error == PAL_ERR_NOT_FOUND)
            ? 126 : 127;
        rt_free_argv(argv, argc);
        return rt_managed_from_cstr("");
    }

    pal_channel_t output = pal_proc_stdout(process);
    if (output.index == PAL_CHANNEL_NULL.index &&
        output.generation == PAL_CHANNEL_NULL.generation) {
        pal_proc_close(process);
        rt_free_argv(argv, argc);
        g_last_proc_exit = 127;
        return rt_managed_from_cstr("");
    }

    size_t cap = 4096;
    size_t len = 0;
    char *buf = (char *)pal_alloc((int64_t)cap);
    if (!buf) {
        pal_channel_close(output);
        pal_proc_close(process);
        rt_free_argv(argv, argc);
        return rt_managed_from_cstr("");
    }

    int capture_failed = 0;
    for (;;) {
        pal_bytes_t chunk = pal_channel_recv(output);
        if (!chunk.data || chunk.len <= 0) {
            pal_free(chunk.data);
            break;
        }
        if ((uint64_t)chunk.len > SIZE_MAX - len - 1) {
            pal_free(chunk.data);
            capture_failed = 1;
            break;
        }
        size_t required = len + (size_t)chunk.len + 1;
        while (required > cap) {
            if (cap > SIZE_MAX / 2 || cap >= (size_t)INT64_MAX / 2) {
                capture_failed = 1;
                break;
            }
            cap *= 2;
        }
        if (capture_failed) {
            pal_free(chunk.data);
            break;
        }
        char *grown = (char *)pal_realloc(buf, (int64_t)cap);
        if (!grown) {
            pal_free(chunk.data);
            capture_failed = 1;
            break;
        }
        buf = grown;
        memcpy(buf + len, chunk.data, (size_t)chunk.len);
        len += (size_t)chunk.len;
        pal_free(chunk.data);
    }

    pal_channel_close(output);
    if (capture_failed) {
        pal_proc_close(process);
        pal_free(buf);
        rt_free_argv(argv, argc);
        return rt_managed_from_cstr("");
    }
    buf[len] = '\0';
    g_last_proc_exit = pal_proc_wait(process);
    pal_proc_close(process);
    char *managed = rt_managed_from_slice(buf, len);
    pal_free(buf);
    rt_free_argv(argv, argc);
    return managed;
}

char *rt_proc_capture_argv(const char *cmd, void *args_vec) {
    return rt_proc_capture_with_options(cmd, args_vec, NULL, 0);
}

// Thread-local exit status of the most recent argv-based capture. Mirrors the
// shell capture's implicit status without needing an extra out-parameter that
// Mire cannot express. Single mire process = single sequential proc user.
int64_t rt_proc_last_exit(void) {
    return g_last_proc_exit;
}

// Extended argv capture: optional working directory + optional stderr merge.
char *rt_proc_capture_argv2(const char *cmd, void *args_vec, const char *cwd, int64_t merge_err) {
    return rt_proc_capture_with_options(cmd, args_vec, cwd, merge_err != 0);
}

// ── Asynchronous argv-based process ─────────────────────────────────────────
// A language server cannot stop answering requests while a compiler runs, so
// the blocking capture above is not enough: the child has to keep running
// while the program serves other work. A job owns the child and a reader
// thread; the program starts a job, goes on with its own work, and collects
// the output once the job reports that it finished.
//
// The command and its arguments are still handed over separately, so nothing
// in an argument can be reinterpreted as shell syntax.

typedef struct rt_proc_job {
    int64_t id;
    char **argv;
    int64_t argc;
    char *cwd;
    pal_spawn_flags flags;
    char *buf;
    size_t len;
    size_t cap;
    int64_t status;
    volatile int done;
    volatile int cancelled;
    volatile int failed;
    pthread_t thread;
    struct rt_proc_job *next;
} rt_proc_job_t;

static pthread_mutex_t g_proc_jobs_lock = PTHREAD_MUTEX_INITIALIZER;
static rt_proc_job_t *g_proc_jobs = NULL;
static int64_t g_proc_job_counter = 0;

static void rt_proc_job_append(char *data, size_t length, rt_proc_job_t *job) {
    if (!data || length == 0) return;
    if (job->len + length + 1 > job->cap) {
        size_t required = job->len + length + 1;
        size_t capacity = job->cap ? job->cap : 4096;
        while (capacity < required) {
            if (capacity > SIZE_MAX / 2) { capacity = required; break; }
            capacity *= 2;
        }
        char *grown = (char *)pal_realloc(job->buf, (int64_t)capacity);
        if (!grown) return;
        job->buf = grown;
        job->cap = capacity;
    }
    memcpy(job->buf + job->len, data, length);
    job->len += length;
}

static rt_proc_job_t *rt_proc_job_find(int64_t id) {
    rt_proc_job_t *job = g_proc_jobs;
    while (job) {
        if (job->id == id) return job;
        job = job->next;
    }
    return NULL;
}

// Take the job out of the registry. The caller must hold the lock.
static bool rt_proc_job_unlink(rt_proc_job_t *job) {
    rt_proc_job_t **link = &g_proc_jobs;
    while (*link) {
        if (*link == job) { *link = job->next; return true; }
        link = &(*link)->next;
    }
    return false;
}

static void rt_proc_job_free(rt_proc_job_t *job) {
    if (!job) return;
    if (job->buf) pal_free(job->buf);
    if (job->cwd) pal_free(job->cwd);
    if (job->argv) rt_free_argv(job->argv, job->argc);
    pal_free(job);
}

// The reader thread owns the child process and its pipe: a PAL resource
// belongs to the thread that opened it, and the thread that waits for the
// child is the one that has to use both.
static void *rt_proc_job_reader(void *argument) {
    rt_proc_job_t *job = (rt_proc_job_t *)argument;

    pal_process_t process = pal_proc_create_in_directory(
        (const char **)job->argv, job->cwd, job->flags,
        PAL_CHANNEL_NULL, PAL_CHANNEL_NULL, PAL_CHANNEL_NULL);
    if (process.index == PAL_PROCESS_NULL.index &&
        process.generation == PAL_PROCESS_NULL.generation) {
        job->status = 127;
        job->failed = 1;
        goto finished;
    }

    pal_channel_t output = pal_proc_stdout(process);
    if (output.index == PAL_CHANNEL_NULL.index &&
        output.generation == PAL_CHANNEL_NULL.generation) {
        job->status = 127;
        job->failed = 1;
        pal_proc_close(process);
        goto finished;
    }

    // Drain the pipe first: the child cannot exit while its output is still
    // queued, so the read has to run to the end before the wait. The wait on
    // the pipe is bounded, because a cancellation has to be noticed even while
    // the child is quiet.
    for (;;) {
        if (job->cancelled) {
            pal_proc_kill(process);
            break;
        }
        int64_t ready = pal_channel_wait(output, 100);
        if (ready < 0) break;
        if (ready == 0) continue;
        pal_bytes_t chunk = pal_channel_recv(output);
        if (!chunk.data || chunk.len <= 0) {
            pal_free(chunk.data);
            break;
        }
        rt_proc_job_append(chunk.data, (size_t)chunk.len, job);
        pal_free(chunk.data);
    }
    job->status = pal_proc_wait(process);
    pal_channel_close(output);
    pal_proc_close(process);

finished:
    pthread_mutex_lock(&g_proc_jobs_lock);
    job->done = 1;
    pthread_mutex_unlock(&g_proc_jobs_lock);
    return NULL;
}

// Start `cmd` with `args` — an explicit argument vector — and return a job
// handle. The child runs in the background; use `rt_proc_poll` to ask whether
// it finished and `rt_proc_take` to collect its output. Returns 0 when the
// process could not be started.
int64_t rt_proc_start_argv2(const char *cmd, void *args_vec, const char *cwd, int64_t merge_err) {
    if (!cmd || !args_vec) return 0;
    int64_t argc = 0;
    char **argv = rt_build_argv(cmd, args_vec, &argc);
    if (!argv) return 0;

    rt_proc_job_t *job = (rt_proc_job_t *)pal_alloc((int64_t)sizeof(rt_proc_job_t));
    if (!job) {
        rt_free_argv(argv, argc);
        return 0;
    }
    memset(job, 0, sizeof(*job));
    job->argv = argv;
    job->argc = argc;
    job->status = -1;
    job->flags = PAL_SPAWN_CAPTURE_STDOUT;
    if (merge_err) job->flags |= PAL_SPAWN_MERGE_STDERR;
    if (cwd && cwd[0] != '\0') {
        size_t length = strlen(cwd);
        job->cwd = (char *)pal_alloc((int64_t)(length + 1));
        if (!job->cwd) {
            rt_free_argv(argv, argc);
            pal_free(job);
            return 0;
        }
        memcpy(job->cwd, cwd, length + 1);
    }

    pthread_mutex_lock(&g_proc_jobs_lock);
    job->id = ++g_proc_job_counter;
    job->next = g_proc_jobs;
    g_proc_jobs = job;
    pthread_mutex_unlock(&g_proc_jobs_lock);

    if (pthread_create(&job->thread, NULL, rt_proc_job_reader, job) != 0) {
        // Without a reader thread nobody drains the pipe, so the child would
        // block on its first write. Report the failure instead of hanging.
        pthread_mutex_lock(&g_proc_jobs_lock);
        rt_proc_job_unlink(job);
        pthread_mutex_unlock(&g_proc_jobs_lock);
        rt_proc_job_free(job);
        return 0;
    }

    return job->id;
}

// 1 when the job has finished and its output is ready, 0 while it is still
// running, -1 when the handle is unknown.
int64_t rt_proc_poll(int64_t id) {
    pthread_mutex_lock(&g_proc_jobs_lock);
    rt_proc_job_t *job = rt_proc_job_find(id);
    int64_t result = job ? (job->done ? 1 : 0) : -1;
    pthread_mutex_unlock(&g_proc_jobs_lock);
    return result;
}

// Collect the output of a finished job and release it. The exit status of the
// child is left for `rt_proc_last_exit`. Returns an empty string when the job
// is unknown or still running.
char *rt_proc_take(int64_t id) {
    bool release = false;
    rt_proc_job_t *job = NULL;
    pthread_mutex_lock(&g_proc_jobs_lock);
    job = rt_proc_job_find(id);
    if (job && job->done) release = rt_proc_job_unlink(job);
    pthread_mutex_unlock(&g_proc_jobs_lock);
    if (!job || !release) return rt_managed_from_cstr("");
    // The reader owns the process and the pipe; joining it makes sure both
    // are closed before the job itself goes away.
    pthread_join(job->thread, NULL);
    g_last_proc_exit = job->status;
    char *managed = job->buf ? rt_managed_from_slice(job->buf, job->len)
                             : rt_managed_from_cstr("");
    rt_proc_job_free(job);
    return managed;
}
// Stop a running job and release it. The child is terminated, so a build that
// is no longer needed does not keep the machine busy.
void rt_proc_cancel(int64_t id) {
    bool release = false;
    rt_proc_job_t *job = NULL;
    pthread_mutex_lock(&g_proc_jobs_lock);
    job = rt_proc_job_find(id);
    if (job) {
        job->cancelled = 1;
        if (job->done) release = rt_proc_job_unlink(job);
    }
    pthread_mutex_unlock(&g_proc_jobs_lock);
    if (!job) return;
    // The reader notices the request, stops the child and finishes; the join
    // waits for that to happen.
    pthread_join(job->thread, NULL);
    if (!release) {
        pthread_mutex_lock(&g_proc_jobs_lock);
        release = rt_proc_job_unlink(job);
        pthread_mutex_unlock(&g_proc_jobs_lock);
    }
    if (release) rt_proc_job_free(job);
}

// Read one line from the controlling terminal. No shell, no subprocess.
// Non-interactive contexts (no /dev/tty) default to "y" so a Y/n prompt can
// proceed — the same default the shell-based `read ... || echo y` produced.
char *rt_read_tty(void) {
    char buf[256];
    int64_t read_length = pal_tty_read_line(buf, (int64_t)sizeof(buf));
    if (read_length <= 0 || read_length >= (int64_t)sizeof(buf))
        return rt_managed_from_cstr("y");
    size_t len = (size_t)read_length;
    while (len > 0 && (buf[len - 1] == '\n' || buf[len - 1] == '\r')) {
        buf[--len] = '\0';
    }
    return rt_managed_from_slice(buf, len);
}

// Safe channel receive into a caller-owned buffer.
// Bridges the PAL pal_bytes_t return (heap-allocated) into a fixed
// caller buffer, releasing the PAL allocation. Returns bytes copied.
int64_t rt_channel_recv_into(int64_t ch_handle, char *buf, int64_t capacity) {
    if (!buf || capacity <= 0) return 0;
    pal_channel_t ch = { (uint32_t)ch_handle, (uint32_t)((uint64_t)ch_handle >> 32) };
    pal_bytes_t out = pal_channel_recv(ch);
    if (!out.data || out.len <= 0) return 0;
    int64_t n = out.len < capacity ? out.len : capacity;
    if (n > 0) memcpy(buf, out.data, (size_t)n);
    pal_free(out.data);
    return n;
}

// ── 5x7 bitmap font (public domain, standard font5x7) ────────────────
// 95 printable ASCII glyphs (code 32..126), each 5 columns × 7 rows.
// Bit 0 of each column byte = top pixel, bit 6 = bottom.
// Data adapted from the standard font5x7 public-domain release.
static const uint8_t s_font5x7[95][5] = {
    {0x00,0x00,0x00,0x00,0x00}, // 0x20 space
    {0x00,0x00,0x5F,0x00,0x00}, // 0x21 !
    {0x00,0x07,0x00,0x07,0x00}, // 0x22 "
    {0x14,0x7F,0x14,0x7F,0x14}, // 0x23 #
    {0x24,0x2A,0x71,0x2A,0x12}, // 0x24 $
    {0x23,0x13,0x08,0x64,0x62}, // 0x25 %
    {0x36,0x49,0x55,0x22,0x50}, // 0x26 &
    {0x00,0x05,0x03,0x00,0x00}, // 0x27 '
    {0x00,0x1C,0x22,0x41,0x00}, // 0x28 (
    {0x00,0x41,0x22,0x1C,0x00}, // 0x29 )
    {0x08,0x2A,0x1C,0x2A,0x08}, // 0x2A *
    {0x08,0x08,0x3E,0x08,0x08}, // 0x2B +
    {0x00,0x00,0x50,0x00,0x00}, // 0x2C ,
    {0x08,0x08,0x08,0x08,0x08}, // 0x2D -
    {0x00,0x00,0x60,0x00,0x00}, // 0x2E .
    {0x20,0x10,0x08,0x04,0x02}, // 0x2F /
    {0x3E,0x51,0x49,0x45,0x3E}, // 0x30 0
    {0x00,0x42,0x7F,0x40,0x00}, // 0x31 1
    {0x62,0x93,0x91,0x91,0x4E}, // 0x32 2
    {0x22,0x81,0x91,0x91,0x7E}, // 0x33 3
    {0x18,0x28,0x24,0x3F,0x20}, // 0x34 4
    {0x7F,0x89,0x89,0x89,0x06}, // 0x35 5
    {0x7E,0x89,0x89,0x89,0x76}, // 0x36 6
    {0x01,0x71,0x09,0x05,0x03}, // 0x37 7
    {0x36,0x49,0x49,0x49,0x36}, // 0x38 8
    {0x06,0x49,0x49,0x29,0x1E}, // 0x39 9
    {0x00,0x00,0x24,0x00,0x00}, // 0x3A :
    {0x00,0x50,0x30,0x00,0x00}, // 0x3B ;
    {0x00,0x08,0x14,0x22,0x41}, // 0x3C <
    {0x00,0x14,0x14,0x14,0x14}, // 0x3D =
    {0x41,0x22,0x14,0x08,0x00}, // 0x3E >
    {0x02,0x01,0x51,0x09,0x06}, // 0x3F ?
    {0x3E,0x41,0x5D,0x59,0x1E}, // 0x40 @
    {0x7E,0x09,0x09,0x09,0x7E}, // 0x41 A
    {0x7F,0x49,0x49,0x49,0x3E}, // 0x42 B
    {0x7E,0x41,0x41,0x41,0x22}, // 0x43 C
    {0x7F,0x41,0x41,0x41,0x3E}, // 0x44 D
    {0x7F,0x49,0x49,0x49,0x41}, // 0x45 E
    {0x7F,0x09,0x09,0x09,0x01}, // 0x46 F
    {0x7E,0x41,0x41,0x51,0x72}, // 0x47 G
    {0x7F,0x08,0x08,0x08,0x7F}, // 0x48 H
    {0x41,0x41,0x7F,0x41,0x41}, // 0x49 I
    {0x07,0x04,0x04,0x04,0x7C}, // 0x4A J
    {0x7F,0x08,0x14,0x22,0x41}, // 0x4B K
    {0x7F,0x40,0x40,0x40,0x40}, // 0x4C L
    {0x7F,0x02,0x0C,0x02,0x7F}, // 0x4D M
    {0x7F,0x04,0x08,0x10,0x7F}, // 0x4E N
    {0x7E,0x41,0x41,0x41,0x7E}, // 0x4F O
    {0x7F,0x09,0x09,0x09,0x06}, // 0x50 P
    {0x7E,0x41,0x51,0x21,0x5E}, // 0x51 Q
    {0x7F,0x09,0x19,0x29,0x46}, // 0x52 R
    {0x46,0x49,0x49,0x49,0x31}, // 0x53 S
    {0x01,0x01,0x7F,0x01,0x01}, // 0x54 T
    {0x3F,0x40,0x40,0x40,0x3F}, // 0x55 U
    {0x1F,0x20,0x40,0x20,0x1F}, // 0x56 V
    {0x7F,0x20,0x18,0x20,0x7F}, // 0x57 W
    {0x63,0x14,0x08,0x14,0x63}, // 0x58 X
    {0x03,0x04,0x78,0x04,0x03}, // 0x59 Y
    {0x61,0x51,0x49,0x45,0x43}, // 0x5A Z
    {0x00,0x7F,0x41,0x41,0x00}, // 0x5B [
    {0x02,0x04,0x08,0x10,0x20}, // 0x5C backslash
    {0x00,0x41,0x41,0x7F,0x00}, // 0x5D ]
    {0x04,0x02,0x01,0x02,0x04}, // 0x5E ^
    {0x40,0x40,0x40,0x40,0x40}, // 0x5F _
    {0x00,0x01,0x02,0x04,0x00}, // 0x60 `
    {0x20,0x54,0x54,0x54,0x78}, // 0x61 a
    {0x7F,0x48,0x44,0x44,0x38}, // 0x62 b
    {0x38,0x44,0x44,0x44,0x20}, // 0x63 c
    {0x38,0x44,0x44,0x48,0x7F}, // 0x64 d
    {0x38,0x54,0x54,0x54,0x18}, // 0x65 e
    {0x01,0x7F,0x09,0x09,0x06}, // 0x66 f
    {0x00,0x38,0x44,0x44,0x38}, // 0x67 g
    {0x7F,0x08,0x04,0x04,0x38}, // 0x68 h
    {0x00,0x00,0x4F,0x00,0x00}, // 0x69 i
    {0x20,0x40,0x40,0x40,0x4F}, // 0x6A j
    {0x00,0x7F,0x10,0x28,0x44}, // 0x6B k
    {0x00,0x41,0x40,0x40,0x40}, // 0x6C l
    {0x7C,0x04,0x38,0x04,0x78}, // 0x6D m
    {0x7C,0x08,0x04,0x04,0x78}, // 0x6E n
    {0x38,0x44,0x44,0x44,0x38}, // 0x6F o
    {0x7C,0x14,0x14,0x14,0x08}, // 0x70 p
    {0x08,0x14,0x14,0x14,0x7C}, // 0x71 q
    {0x7C,0x08,0x04,0x04,0x08}, // 0x72 r
    {0x24,0x4A,0x4A,0x4A,0x12}, // 0x73 s
    {0x04,0x04,0x7F,0x04,0x04}, // 0x74 t
    {0x3C,0x40,0x40,0x40,0x3C}, // 0x75 u
    {0x1C,0x20,0x40,0x20,0x1C}, // 0x76 v
    {0x3C,0x40,0x70,0x40,0x3C}, // 0x77 w
    {0x44,0x28,0x10,0x28,0x44}, // 0x78 x
    {0x0C,0x50,0x50,0x50,0x3C}, // 0x79 y
    {0x44,0x64,0x54,0x4C,0x44}, // 0x7A z
    {0x00,0x08,0x14,0x22,0x41}, // 0x7B {
    {0x00,0x00,0xFF,0x00,0x00}, // 0x7C |
    {0x41,0x22,0x14,0x08,0x00}, // 0x7D }
    {0x08,0x04,0x08,0x10,0x08}, // 0x7E ~
};

// ── UTF-8 decoding for the bitmap font ──────────────────────────────
// Decode the codepoint whose UTF-8 sequence starts at byte index `i` in
// `s`. Returns the codepoint and writes the sequence length (1..4) to
// *seq_len. Invalid/truncated sequences degrade to the raw byte.
// Assumes `s` is a valid NUL-terminated string (Mire managed strings are).
static int64_t utf8_decode_at(const char *s, int64_t i, int64_t *seq_len) {
    const unsigned char *u = (const unsigned char *)s;
    unsigned char b = u[i];
    if (b < 0x80) { *seq_len = 1; return b; }
    if (u[i+1] && (b & 0xE0) == 0xC0 && (u[i+1] & 0xC0) == 0x80) {
        *seq_len = 2;
        return ((int64_t)(b & 0x1F) << 6) | (u[i+1] & 0x3F);
    }
    if (u[i+1] && u[i+2] && (b & 0xF0) == 0xE0 && (u[i+1] & 0xC0) == 0x80 && (u[i+2] & 0xC0) == 0x80) {
        *seq_len = 3;
        return ((int64_t)(b & 0x0F) << 12) | ((int64_t)(u[i+1] & 0x3F) << 6) | (u[i+2] & 0x3F);
    }
    if (u[i+1] && u[i+2] && u[i+3] && (b & 0xF8) == 0xF0 && (u[i+1] & 0xC0) == 0x80 && (u[i+2] & 0xC0) == 0x80 && (u[i+3] & 0xC0) == 0x80) {
        *seq_len = 4;
        return ((int64_t)(b & 0x07) << 18) | ((int64_t)(u[i+1] & 0x3F) << 12) |
               ((int64_t)(u[i+2] & 0x3F) << 6) | (u[i+3] & 0x3F);
    }
    *seq_len = 1;
    return b;
}

// Codepoint at UTF-8 byte offset i (for Mire draw loops).
int64_t rt_font_char_at(const char *s, int64_t i) {
    if (!s || i < 0) return '?';
    int64_t len = 0;
    return utf8_decode_at(s, i, &len);
}

// Byte-length of the UTF-8 sequence starting at byte offset i (1..4).
int64_t rt_font_char_len(const char *s, int64_t i) {
    if (!s || i < 0) return 1;
    int64_t len = 0;
    utf8_decode_at(s, i, &len);
    return len;
}

// ── Latin-1 (Spanish) glyph support ─────────────────────────────────
// Accented letters are the base glyph with a small accent mark drawn on
// the free top rows; special punctuation (¡ ¿) has dedicated glyphs.
static int latin1_accent_pixel(int accent, int col, int row) {
    switch (accent) {
        case 1: // acute ´
            return (col == 2 && row == 0) || (col == 3 && row == 1);
        case 2: // grave `
            return (col == 2 && row == 0) || (col == 1 && row == 1);
        case 3: // circumflex ^
            return (col == 1 && row == 0) || (col == 3 && row == 0) || (col == 2 && row == 1);
        case 4: // tilde ~
            return (col >= 1 && col <= 3 && row == 0);
        case 5: // diaeresis ¨
            return (col == 1 && row == 0) || (col == 3 && row == 0);
        case 6: // cedilla ¸ (hook under the letter)
            return ((col == 0 || col == 1) && row == 6);
        default:
            return 0;
    }
}

// Map a Latin-1 codepoint to its base ASCII letter + accent id (1..6).
// Returns 0 for codepoints without a base-letter decomposition.
static int latin1_base_accent(int64_t cp, int *accent) {
    switch (cp) {
        case 0xC0: *accent = 2; return 'A'; case 0xC1: *accent = 1; return 'A';
        case 0xC2: *accent = 3; return 'A'; case 0xC3: *accent = 4; return 'A';
        case 0xC4: *accent = 5; return 'A'; case 0xC5: *accent = 0; return 'A';
        case 0xC7: *accent = 6; return 'C';
        case 0xC8: *accent = 2; return 'E'; case 0xC9: *accent = 1; return 'E';
        case 0xCA: *accent = 3; return 'E'; case 0xCB: *accent = 5; return 'E';
        case 0xCC: *accent = 2; return 'I'; case 0xCD: *accent = 1; return 'I';
        case 0xCE: *accent = 3; return 'I'; case 0xCF: *accent = 5; return 'I';
        case 0xD1: *accent = 4; return 'N';
        case 0xD2: *accent = 2; return 'O'; case 0xD3: *accent = 1; return 'O';
        case 0xD4: *accent = 3; return 'O'; case 0xD5: *accent = 4; return 'O';
        case 0xD6: *accent = 5; return 'O';
        case 0xD9: *accent = 2; return 'U'; case 0xDA: *accent = 1; return 'U';
        case 0xDB: *accent = 3; return 'U'; case 0xDC: *accent = 5; return 'U';
        case 0xDD: *accent = 1; return 'Y';
        case 0xE0: *accent = 2; return 'a'; case 0xE1: *accent = 1; return 'a';
        case 0xE2: *accent = 3; return 'a'; case 0xE3: *accent = 4; return 'a';
        case 0xE4: *accent = 5; return 'a'; case 0xE5: *accent = 0; return 'a';
        case 0xE7: *accent = 6; return 'c';
        case 0xE8: *accent = 2; return 'e'; case 0xE9: *accent = 1; return 'e';
        case 0xEA: *accent = 3; return 'e'; case 0xEB: *accent = 5; return 'e';
        case 0xEC: *accent = 2; return 'i'; case 0xED: *accent = 1; return 'i';
        case 0xEE: *accent = 3; return 'i'; case 0xEF: *accent = 5; return 'i';
        case 0xF1: *accent = 4; return 'n';
        case 0xF2: *accent = 2; return 'o'; case 0xF3: *accent = 1; return 'o';
        case 0xF4: *accent = 3; return 'o'; case 0xF5: *accent = 4; return 'o';
        case 0xF6: *accent = 5; return 'o';
        case 0xF8: *accent = 0; return 'o';
        case 0xF9: *accent = 2; return 'u'; case 0xFA: *accent = 1; return 'u';
        case 0xFB: *accent = 3; return 'u'; case 0xFC: *accent = 5; return 'u';
        case 0xFD: *accent = 1; return 'y'; case 0xFF: *accent = 5; return 'y';
        default: return 0;
    }
}

// Special punctuation glyphs: ¡ (0xA1) and ¿ (0xBF).
static int latin1_special_pixel(int64_t cp, int col, int row) {
    if (col < 0 || col >= 5 || row < 0 || row >= 7) return 0;
    if (cp == 0xA1) { // ¡ inverted exclamation: dot on top, bar below
        if (col == 2) {
            if (row == 0) return 1;
            if (row >= 3 && row <= 6) return 1;
        }
        return 0;
    }
    if (cp == 0xBF) { // ¿ inverted question mark
        static const uint8_t inv_q[5] = {0x04,0x48,0x48,0x28,0x10};
        return (inv_q[col] >> row) & 1;
    }
    return 0;
}

int64_t rt_font_get_pixel(int64_t ch, int64_t col, int64_t row) {
    if (col < 0 || col >= 5 || row < 0 || row >= 7) return 0;
    int64_t cp = ch;
    if (cp >= 32 && cp <= 126) {
        return (s_font5x7[cp - 32][col] >> row) & 1;
    }
    if (cp >= 0xA1 && cp <= 0xFF) {
        if (latin1_special_pixel(cp, col, row)) return 1;
        int accent = 0;
        int base = latin1_base_accent(cp, &accent);
        if (base) {
            if (accent && latin1_accent_pixel(accent, col, row)) return 1;
            return (s_font5x7[base - 32][col] >> row) & 1;
        }
    }
    return (s_font5x7['?' - 32][col] >> row) & 1;
}

// ── Sandbox bridges ────────────────────────────────────────────
// Why these exist instead of calling the PAL directly from Mire:
//
// The compiler has exactly one rule for a `:str` returned by an extern —
// if the name starts with `pal_`, it assumes a malloc'd buffer, copies it with
// rt_managed_from_cstr and then calls free() on it. That is right for an
// owned buffer and catastrophic for a borrowed one: freeing a static buffer
// is undefined behaviour, and the compiler would do it on every call.
//
// So anything the PAL hands back as [BORROWED] crosses into Mire through an
// `rt_` bridge instead. `rt_`-prefixed str returns take the other branch
// (rt_managed_ensure_managed, copy without free), which is what a borrowed
// pointer needs. This keeps the ownership correct without adding an ownership
// annotation to the language, which would be a compiler change.
//
// If a compiler ever grows a `borrowed` marker on extern signatures, these
// bridges can be deleted and the PAL called directly.

// [BORROWED] Process-wide static / thread-local; the compiler makes the copy.
const char *rt_sbx_get_root(void) {
    return pal_sbx_get_root();
}

// [BORROWED] Thread-local; the compiler makes the copy.
const char *rt_sbx_reason_text(void) {
    return pal_sbx_reason_text();
}

// [BORROWED] Thread-local; the compiler makes the copy.
const char *rt_sbx_detail(void) {
    return pal_sbx_detail();
}

// The sandbox root captured at startup, before any program code runs, so that
// a program cannot widen its own sandbox by being the first to ask. The PAL
// deliberately treats NULL as "deny everything"; capture the working
// directory here instead of relying on that fail-closed API value.
void rt_sbx_init(void) {
    // The PAL backend registers itself from an `__attribute__((constructor))`
    // in pal_linux.c. tcc does not always emit the .init_array section for
    // that translation unit, and when it does not, nothing registers the ops
    // and every `pal_*` call falls through to its "no backend" fallback: the
    // clock returns -1, fs returns unsupported, and the failure is silent
    // because the sentinels are plausible return values. Register explicitly
    // here instead. `pal_backend_register` is idempotent (it just stores the
    // static ops table), so running it when the constructor did work is a
    // harmless repeat.
    pal_backend_register();
    char working_directory[PATH_MAX];
    const char *current_directory = pal_env_cwd();
    if (current_directory && strlen(current_directory) < sizeof(working_directory)) {
        memcpy(working_directory, current_directory, strlen(current_directory) + 1);
        pal_sbx_set_root(working_directory);
    } else {
        pal_sbx_set_root(NULL);
    }
}

void rt_sbx_set_tool_home(const char *path) {
    pal_sbx_set_tool_home(path);
}

const char *rt_sbx_get_tool_home(void) {
    return pal_sbx_get_tool_home();
}

// ── Environment bridge ───────────────────────────────────────────
// The PAL symbol is `pal_env_get`, and other packages declare that same name
// with a different Mire type (Kioto declares it as `&str`). Mire keeps one
// type per symbol name, so two declarations of `pal_env_get` in one program
// silently disagree about what the call returns. The bridge therefore has a
// name of its own: `rt_env_get`. The value is [BORROWED] — it belongs to the
// process environment — and the caller copies it when it needs to keep it.
const char *rt_env_get(const char *name) {
    return pal_env_get(name);
}

const char *rt_env_cwd(void) {
    return pal_env_cwd();
}

// ── Shell bridge ───────────────────────────────────────────────
// pal_proc_shell returns [PAL-OWNED] malloc'd output. Freeing it from codegen
// would hit the missing-@free-declaration path described above, so the copy
// and the free both happen here, where they are explicit: the PAL buffer is
// released, and what crosses into Mire is a borrowed thread-local copy.
static MIRE_TLS char g_shell_out[1];
static MIRE_TLS char *g_shell_buf = NULL;
static MIRE_TLS size_t g_shell_buf_cap = 0;

const char *rt_proc_shell(const char *command) {
    char *owned = pal_proc_shell(command);
    if (!owned) {
        g_shell_out[0] = '\0';
        return g_shell_out; // denial or failure; last_error() says which
    }
    // Keep one buffer per thread and grow it, so a shell in a loop does not
    // malloc on every call but a longer result is still not truncated. The
    // guard compares against the size actually reserved, never against a
    // constant: a fixed ceiling lets the first result size the buffer and
    // then copies every later, longer result past its end.
    size_t need = strlen(owned) + 1;
    if (need > g_shell_buf_cap) {
        if (need > (size_t)INT64_MAX) {
            pal_free(owned);
            g_shell_out[0] = '\0';
            return g_shell_out;
        }
        char *grown = (char *)pal_realloc(g_shell_buf, (int64_t)need);
        if (!grown) {
            pal_free(owned);
            g_shell_out[0] = '\0';
            return g_shell_out;
        }
        g_shell_buf = grown;
        g_shell_buf_cap = need;
    }
    memcpy(g_shell_buf, owned, need);
    pal_free(owned);
    return g_shell_buf;
}

int64_t rt_proc_shell_status(void) {
    return pal_proc_shell_status();
}
