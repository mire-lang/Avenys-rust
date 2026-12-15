// streams.c — the standard streams of the process.
//
// The runtime writes to the standard streams straight through the
// descriptors, without libc's buffering: a program that writes a line and
// then crashes still has the line on the terminal, and a program that
// writes from two threads does not interleave inside libc's buffer.
//
// The selectors are the ones the platform layer documents: 1 is the
// standard output, 2 is the standard error and 3 is the standard input.
// A write to the standard input is refused — there is nothing to write to —
// and a selector that is not one of the three is refused as well: the
// answer of a refused write is -1, and the caller is told.
//
// A write writes everything or says that it did not. The descriptor may
// accept fewer bytes than the program gave it, and the write goes on with
// the bytes that are left.
//
// The error flags are per thread. A stream that failed for one thread is
// not failed for the others: the flag answers "did my last write work",
// and that is a question about the thread that asked it.

#include "runtime.h"

#include <errno.h>
#include <string.h>

#if defined(__wasm__)

#include <stdint.h>

typedef struct {
    const void *buf;
    size_t len;
} WasiIovec;

typedef struct {
    void *buf;
    size_t len;
} WasiCiovec;

#if defined(__wasm__)
__attribute__((import_module("wasi_snapshot_preview1")))
__attribute__((import_name("fd_write")))
#endif
extern uint32_t wasi_fd_write(uint32_t fd, const WasiIovec *iovs, size_t count,
                              size_t *written);

#if defined(__wasm__)
__attribute__((import_module("wasi_snapshot_preview1")))
__attribute__((import_name("fd_read")))
#endif
extern uint32_t wasi_fd_read(uint32_t fd, const WasiCiovec *iovs, size_t count,
                             size_t *read_count);

static MIRE_TLS int stream_error_flags[2];

int64_t rt_stream_write(int64_t selector, const void *buffer, int64_t length) {
    if (length < 0) return -1;
    if (length == 0) return 0;
    if (!buffer) return -1;
    int stream_index = selector == 2 ? 1 : 0;
    uint32_t descriptor;
    if (selector == 1) descriptor = 1;
    else if (selector == 2) descriptor = 2;
    else return -1; // the standard input is read, and the rest is not a stream

    const char *cursor = (const char *)buffer;
    size_t left = (size_t)length;
    while (left > 0) {
        WasiIovec iov = { cursor, left };
        size_t bytes_written = 0;
        uint32_t error = wasi_fd_write(descriptor, &iov, 1, &bytes_written);
        if (error != 0) {
            stream_error_flags[stream_index] = 1;
            return -1;
        }
        if (bytes_written == 0) {
            // The host accepted nothing: the write goes on with the same
            // bytes forever, and that is not a write.
            stream_error_flags[stream_index] = 1;
            return -1;
        }
        cursor += bytes_written;
        left -= bytes_written;
    }
    return length;
}

int64_t rt_stream_error(int64_t selector) {
    return stream_error_flags[selector == 2 ? 1 : 0] ? 1 : 0;
}

int64_t rt_stream_clear_error(int64_t selector) {
    stream_error_flags[selector == 2 ? 1 : 0] = 0;
    return 0;
}

// A WebAssembly program cannot ask whether input is waiting: the host
// decides when the program runs, and there is nothing to poll.
int64_t rt_stream_read(void *buffer, int64_t capacity) {
    if (!buffer || capacity < 0) return -1;
    WasiCiovec iov = { buffer, (size_t)capacity };
    size_t bytes_read = 0;
    uint32_t error = wasi_fd_read(0, &iov, 1, &bytes_read);
    return error == 0 ? (int64_t)bytes_read : -1;
}

int64_t rt_stream_available(void) { return -1; }
int64_t rt_stream_wait(int64_t timeout_ms) { (void)timeout_ms; return -1; }
int64_t rt_stream_is_tty(void) { return -1; }

#else

#include <poll.h>
#include <limits.h>
#include <unistd.h>

static MIRE_TLS int stream_error_flags[2];

int64_t rt_stream_write(int64_t selector, const void *buffer, int64_t length) {
    if (length < 0) return -1;
    if (length == 0) return 0;
    if (!buffer) return -1;
    int stream_index = selector == 2 ? 1 : 0;
    int descriptor;
    if (selector == 1) descriptor = STDOUT_FILENO;
    else if (selector == 2) descriptor = STDERR_FILENO;
    else return -1; // the standard input is read, and the rest is not a stream

    // The descriptor may accept fewer bytes than the program gave it, and
    // the write goes on with the bytes that are left: a write that wrote
    // half of a line and said nothing about it was not a write.
    const char *cursor = (const char *)buffer;
    size_t left = (size_t)length;
    while (left > 0) {
        ssize_t written = write(descriptor, cursor, left);
        if (written < 0) {
            if (errno == EINTR) continue;
            stream_error_flags[stream_index] = 1;
            return -1;
        }
        if (written == 0) {
            stream_error_flags[stream_index] = 1;
            return -1;
        }
        cursor += written;
        left -= (size_t)written;
    }
    return length;
}

int64_t rt_stream_error(int64_t selector) {
    return stream_error_flags[selector == 2 ? 1 : 0] ? 1 : 0;
}

int64_t rt_stream_clear_error(int64_t selector) {
    stream_error_flags[selector == 2 ? 1 : 0] = 0;
    return 0;
}

int64_t rt_stream_read(void *buffer, int64_t capacity) {
    if (!buffer || capacity < 0) return -1;
    ssize_t bytes_read;
    do {
        bytes_read = read(STDIN_FILENO, buffer, (size_t)capacity);
    } while (bytes_read < 0 && errno == EINTR);
    return (int64_t)bytes_read;
}

int64_t rt_stream_available(void) {
    struct pollfd descriptor = { .fd = STDIN_FILENO, .events = POLLIN };
    int result = poll(&descriptor, 1, 0);
    if (result < 0) return -1;
    return result > 0 && (descriptor.revents & (POLLIN | POLLHUP)) ? 1 : 0;
}

// Wait for input instead of polling for it. A program that has work of its
// own to do between messages — a language server, for instance — needs to
// wake up on its own schedule, and a spin over `available` would burn a
// core.
int64_t rt_stream_wait(int64_t timeout_ms) {
    if (timeout_ms < 0) timeout_ms = -1;
    if (timeout_ms > INT_MAX) timeout_ms = INT_MAX;
    struct pollfd descriptor = { .fd = STDIN_FILENO, .events = POLLIN };
    int result = poll(&descriptor, 1, (int)timeout_ms);
    if (result < 0) return errno == EINTR ? 0 : -1;
    return result > 0 && (descriptor.revents & (POLLIN | POLLHUP)) ? 1 : 0;
}

int64_t rt_stream_is_tty(void) {
    return isatty(STDIN_FILENO) ? 1 : 0;
}

#endif
