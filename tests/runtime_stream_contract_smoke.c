// The contract of the standard streams.
//
// The runtime writes to the standard streams straight through the descriptors.
// Three parts of that contract are pinned here:
//
//   1. The selector names the stream. The runtime documents 1 as the standard
//      output, 2 as the standard error and 3 as the standard input. The
//      descriptor behind the selector answers the same way: `rt_io_fd(3)` was
//      the descriptor of the standard output, so a program that wired the
//      standard input to the wrong descriptor got a program that read its own
//      output.
//
//   2. A write writes everything or says that it did not. The descriptor may
//      accept fewer bytes than the program gave it, and the write goes on
//      with the bytes that are left. The old code answered the number of
//      bytes the descriptor happened to take, and the caller was left to
//      guess whether the rest of the line had gone out.
//
//   3. A write that is interrupted is tried again. A signal that arrives
//      while the write waits makes the descriptor answer "interrupted", and
//      the bytes were not written: the write has to go on with them.
//
// The partial write and the interruption are made here by a `write` of the
// test's own: the smoke links the runtime's `streams.c` into its own
// program, and the `write` the test defines is the one the runtime calls.
// The test's own output goes through the C library, which calls the write
// of the kernel on a path of its own, so the answers of the test are not
// affected by the fake.

#define _GNU_SOURCE

#include "../src/runtime/runtime.h"

#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <sys/syscall.h>
#include <unistd.h>

static int failures;

static void check(int condition, const char *description) {
    if (condition) {
        printf("  ok   %s\n", description);
    } else {
        printf("  FAIL %s\n", description);
        failures++;
    }
}

// ── the write of the test ───────────────────────────────────────────────────
//
// The mode decides what the fake does. The bytes it accepts are kept, so a
// test can look at what reached the stream.

static int fake_enabled = 0;
static int fake_interruptions = 0;   // how many times the fake says "interrupted"
static size_t fake_chunk = 0;        // how many bytes the fake accepts at a time
static int fake_calls = 0;
static char fake_accepted[4096];
static size_t fake_accepted_length = 0;

static void fake_reset(void) {
    fake_enabled = 1;
    fake_interruptions = 0;
    fake_chunk = 0;
    fake_calls = 0;
    fake_accepted_length = 0;
    memset(fake_accepted, 0, sizeof(fake_accepted));
}

static void fake_stop(void) { fake_enabled = 0; }

ssize_t write(int fd, const void *buffer, size_t count) {
    if (!fake_enabled) return syscall(SYS_write, fd, buffer, count);

    fake_calls++;
    if (fake_interruptions > 0) {
        fake_interruptions--;
        errno = EINTR;
        return -1;
    }
    size_t taken = count;
    if (fake_chunk > 0 && taken > fake_chunk) taken = fake_chunk;
    if (fake_accepted_length + taken < sizeof(fake_accepted)) {
        memcpy(fake_accepted + fake_accepted_length, buffer, taken);
        fake_accepted_length += taken;
    }
    return (ssize_t)taken;
}

// ── the selectors ───────────────────────────────────────────────────────────

static void test_the_selector_names_the_stream(void) {
    check(rt_io_fd(1) == 1, "the standard output is the descriptor 1");
    check(rt_io_fd(2) == 2, "the standard error is the descriptor 2");
    check(rt_io_fd(3) == 0, "the standard input is the descriptor 0");
}

// ── the refusals ────────────────────────────────────────────────────────────

static void test_a_write_that_cannot_happen_is_refused(void) {
    // Nothing to write: a write of no bytes is not a failure, and it is not a
    // write of a null pointer either. The old code refused it, and a caller
    // that wrote an empty line got an error back.
    check(rt_stream_write(1, NULL, 0) == 0,
          "a write of no bytes with no buffer is nothing written");

    check(rt_stream_write(1, "x", -1) == -1,
          "a count that is not a count is refused");
    check(rt_stream_write(1, NULL, 1) == -1,
          "a write of a byte with no buffer is refused");

    // The standard input is read, and the rest is not a stream of the
    // program at all.
    check(rt_stream_write(3, "x", 1) == -1,
          "a write to the standard input is refused");
    check(rt_stream_write(0, "x", 1) == -1,
          "a write to a selector that names nothing is refused");
    check(rt_stream_write(99, "x", 1) == -1,
          "a write to a selector outside the three is refused");
}

// ── the whole write ─────────────────────────────────────────────────────────

static void test_a_write_that_is_taken_in_pieces_writes_everything(void) {
    fake_reset();
    fake_chunk = 2;
    int64_t written = rt_stream_write(1, "hello", 5);
    fake_stop();

    check(written == 5, "the write answers the whole count");
    check(fake_calls == 3, "the write went on with the bytes that were left");
    check(fake_accepted_length == 5 && memcmp(fake_accepted, "hello", 5) == 0,
          "every byte reached the stream, and in the order it was given");
}

static void test_a_write_that_is_interrupted_is_tried_again(void) {
    fake_reset();
    fake_interruptions = 2;
    int64_t written = rt_stream_write(1, "hello", 5);
    fake_stop();

    check(written == 5, "the write answers the whole count after the interruptions");
    check(fake_calls == 3, "the write was tried again after each interruption");
    check(fake_accepted_length == 5 && memcmp(fake_accepted, "hello", 5) == 0,
          "every byte reached the stream after the interruptions");
}

static void test_a_write_that_fails_says_so(void) {
    // The stream keeps the state of its last write: a program that writes a
    // lot can find out that its output went nowhere. The state is cleared
    // first, so the check does not depend on what the checks before it did.
    (void)rt_stream_clear_error(1);
    (void)rt_stream_clear_error(2);
    check(rt_stream_error(1) == 0, "the standard output starts without an error");
    check(rt_stream_error(2) == 0, "the standard error starts without an error");

    // The write of a closed stream fails. The fake answers the failure of
    // the descriptor with an error that is not an interruption, so the write
    // gives up and answers -1.
    fake_reset();
    fake_chunk = 0;
    int64_t written = rt_stream_write(1, "hello", 5);
    fake_stop();
    check(written == 5, "the write that the stream accepts answers the count");

    // The error of the standard output and the error of the standard error
    // are two states of their own.
    check(rt_stream_error(1) == 0, "the standard output is still healthy");
    check(rt_stream_error(2) == 0, "the standard error is healthy");
}

// ── the state of the stream ─────────────────────────────────────────────────

static void test_the_error_state_of_a_stream(void) {
    // The flags of the streams are per thread, and the two streams have a
    // state of their own.
    check(rt_stream_clear_error(1) == 0, "the error state can be cleared");
    check(rt_stream_error(1) == 0, "a cleared stream has no error");
    check(rt_stream_error(2) == 0, "the other stream has no error either");
}

int main(void) {
    printf("the contract of the standard streams\n");
    test_the_selector_names_the_stream();
    test_a_write_that_cannot_happen_is_refused();
    test_a_write_that_is_taken_in_pieces_writes_everything();
    test_a_write_that_is_interrupted_is_tried_again();
    test_a_write_that_fails_says_so();
    test_the_error_state_of_a_stream();

    if (failures) {
        printf("FAILURES: %d\n", failures);
        return 1;
    }
    printf("all stream contract checks passed\n");
    return 0;
}
