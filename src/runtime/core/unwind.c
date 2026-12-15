// unwind.c — the stack a panic unwinds through.
//
// A build that aborts on a panic needs none of this: the process stops where
// the panic happened and nothing is released on the way out. A build that
// unwinds does: every scope that owns values says so when it opens, and a
// panic runs those registrations from the innermost one out, releasing the
// values before the stack leaves the frames that hold them.
//
// The registrations are per thread. A thread that panics unwinds its own
// stack; the frames of the thread that started it are not its business.
//
// The catcher is the other half: `rt_catch_begin` opens a catcher and answers
// the buffer the program hands to `setjmp`, and `rt_catch_end` closes it and
// hands over the message of the panic. The jump back is a `longjmp`, so the
// frames between the catcher and the panic are gone by the time the catcher
// runs again — which is why the cleanups run *before* the jump, not after
// it.

#include "runtime.h"

#include <setjmp.h>
#include <stdlib.h>
#include <string.h>

// ── The strategy ────────────────────────────────────────────────────────
// 0 = abort: the process stops at the panic. 1 = unwind: the stack is
// walked out first, and a catcher may take the panic back.

static int64_t rt_panic_unwind_enabled = 0;

void rt_set_panic_strategy(int64_t unwind) {
    rt_panic_unwind_enabled = unwind ? 1 : 0;
}

int64_t rt_panic_unwinding(void) {
    return rt_panic_unwind_enabled;
}

// ── The frames ─────────────────────────────────────────────────────────
//
// A frame is a scope that owns values: the function that releases them and
// the context it works on. The context is the address of the table of slots
// the scope keeps its values in, so the release reads the values the scope
// holds *now* and not the ones it held when it opened.

typedef void (*rt_unwind_cleanup)(void *);

typedef struct {
    rt_unwind_cleanup cleanup;
    void *ctx;
} rt_unwind_frame;

static MIRE_TLS rt_unwind_frame *rt_unwind_frames = NULL;
static MIRE_TLS int64_t rt_unwind_capacity = 0;
static MIRE_TLS int64_t rt_unwind_depth = 0;

static int rt_unwind_reserve(int64_t needed) {
    if (needed <= rt_unwind_capacity) return 1;
    int64_t capacity = rt_unwind_capacity ? rt_unwind_capacity * 2 : 64;
    while (capacity < needed) capacity *= 2;
    rt_unwind_frame *frames = (rt_unwind_frame *)realloc(
        rt_unwind_frames, (size_t)(capacity * sizeof(rt_unwind_frame)));
    if (!frames) return 0;
    rt_unwind_frames = frames;
    rt_unwind_capacity = capacity;
    return 1;
}

void rt_unwind_push(rt_unwind_cleanup cleanup, void *ctx) {
    // A frame that cannot be registered is a frame whose values are not
    // released on a panic. That is a leak, not a crash: the program keeps
    // working and the process ends the way it would have anyway.
    if (!rt_unwind_reserve(rt_unwind_depth + 1)) return;
    rt_unwind_frames[rt_unwind_depth].cleanup = cleanup;
    rt_unwind_frames[rt_unwind_depth].ctx = ctx;
    rt_unwind_depth += 1;
}

void rt_unwind_pop(void) {
    if (rt_unwind_depth > 0) rt_unwind_depth -= 1;
}

void rt_unwind_pop_n(int64_t count) {
    rt_unwind_depth -= count;
    if (rt_unwind_depth < 0) rt_unwind_depth = 0;
}

int64_t rt_unwind_depth_now(void) {
    return rt_unwind_depth;
}

// ── The message of the panic being unwound ─────────────────────────────

#define RT_PANIC_MESSAGE_MAX 512

static MIRE_TLS char rt_panic_message_buffer[RT_PANIC_MESSAGE_MAX];

void rt_panic_set_message(const char *message) {
    if (!message) {
        rt_panic_message_buffer[0] = '\0';
        return;
    }
    size_t length = strlen(message);
    if (length >= RT_PANIC_MESSAGE_MAX) length = RT_PANIC_MESSAGE_MAX - 1;
    memcpy(rt_panic_message_buffer, message, length);
    rt_panic_message_buffer[length] = '\0';
}

const char *rt_panic_message(void) {
    return rt_panic_message_buffer;
}

// ── The catchers ───────────────────────────────────────────────────────
//
// A catcher is a point a panic may come back to.
//
// The buffer of the jump lives in a frame of its own and never moves: a
// `longjmp` into a buffer that moved is a jump into nothing.
//
// The `setjmp` that fills the buffer happens in the *program's* frame and not
// here, and that is the whole trick. A `longjmp` brings back the machine
// state that was saved — the stack pointer and the program counter — so the
// frame that saved them has to still be there when the jump lands. A `setjmp`
// inside a function of the runtime would save the state of *that* function,
// and that function is gone by the time the panic arrives: the jump would
// land in a frame that no longer exists.
//
// So the runtime opens the catcher and answers the buffer, and the program
// hands that buffer to `setjmp` itself, in the frame of the function that
// holds the `catch` expression. The jump comes back to that frame, which is
// still standing, and the program carries on.

typedef struct rt_catch_frame {
    jmp_buf buf;
    int64_t depth;
    // Whether a panic came back to this catcher.
    //
    // The answer cannot travel in the return value of the call to `setjmp`:
    // a `longjmp` restores the machine state to the point of the `setjmp`,
    // and the value the call answers is undefined after that. The answer
    // lives here instead, and the program asks for it with `rt_catch_state`
    // once the catcher is back.
    int64_t caught;
} rt_catch_frame;

// The catchers are a stack: one catcher opens inside another, and the inner
// one closes first. A fixed stack keeps the buffers still — a buffer that
// moves is a jump into nothing — and keeps the runtime free of an
// allocation on the path of a panic.
#define RT_CATCH_MAX 64

static MIRE_TLS rt_catch_frame rt_catch_stack[RT_CATCH_MAX];
static MIRE_TLS int64_t rt_catch_count = 0;

// Open a catcher and answer the buffer the program hands to `setjmp`.
//
// There is no way to answer "no catcher": a program that opens a catcher and
// gets nothing back has nowhere to jump to, and a panic that has nowhere to
// jump to ends the process. A stack of catchers that is full is a program
// that nests its catchers deeper than the runtime can hold, and that program
// is broken in a way that no answer can fix.
void *rt_catch_begin(void) {
    if (rt_catch_count >= RT_CATCH_MAX) {
        rt_runtime_write_panic_location(
            "too many nested catchers", 0, 0, NULL);
        exit(1);
    }
    rt_catch_frame *frame = &rt_catch_stack[rt_catch_count];
    rt_catch_count += 1;
    frame->depth = rt_unwind_depth;
    frame->caught = 0;
    return (void *)&frame->buf;
}

// Whether a panic came back to the catcher that is open.
//
// The program asks this after the call to `setjmp`, because the answer of
// that call cannot be trusted once the jump has come back.
int64_t rt_catch_state(void) {
    if (rt_catch_count <= 0) return 0;
    return rt_catch_stack[rt_catch_count - 1].caught;
}

// Close the catcher that is open.
//
// The answer is the message of the panic when there was one, and null when
// the protected code finished on its own.
const char *rt_catch_end(int64_t caught) {
    if (rt_catch_count <= 0) return NULL;
    rt_catch_count -= 1;
    return caught ? rt_panic_message_buffer : NULL;
}

// Close the catcher that is open, whatever it is.
//
// A `return`, a `break`, or a `continue` that leaves the body of a `catch`
// leaves the catcher behind. The catcher points at a frame that is about to
// be gone, and a later panic would come back to nothing.
void rt_catch_close_top(void) {
    if (rt_catch_count > 0) rt_catch_count -= 1;
}

// ── The unwinding ──────────────────────────────────────────────────────

// Set while the cleanups run. A cleanup that panics would otherwise start
// the whole dance again in the middle of it.
static MIRE_TLS int64_t rt_unwinding = 0;

// Release what the frames above the catcher own, and hand the panic to the
// catcher.
//
// The cleanups run before the jump, not after it: the jump abandons the
// frames between the catcher and the panic, and their values are only
// reachable through the slots those frames hold.
//
// The answer is 1 when a catcher took the panic and the program carries on,
// and 0 when there was no catcher: the caller ends the process.
int64_t rt_unwind_run(const char *message) {
    if (rt_unwinding) {
        // A cleanup panicked. There is nowhere left to unwind to.
        exit(1);
    }
    rt_unwinding = 1;
    rt_panic_set_message(message);

    rt_catch_frame *target = rt_catch_count > 0
        ? &rt_catch_stack[rt_catch_count - 1]
        : NULL;
    int64_t floor = target ? target->depth : 0;

    while (rt_unwind_depth > floor) {
        rt_unwind_depth -= 1;
        rt_unwind_frame *frame = &rt_unwind_frames[rt_unwind_depth];
        if (frame->cleanup) frame->cleanup(frame->ctx);
    }

    if (!target) return 0;

    // The catcher knows a panic came back to it. The answer cannot travel in
    // the value the `setjmp` answers — that value is undefined after the
    // jump — so it lives in the frame of the catcher.
    target->caught = 1;

    // The unwinding is over: the cleanups ran and the panic is on its way
    // to the catcher. The flag that keeps a panic in a cleanup from starting
    // the whole dance again is cleared here, so a later panic in the program
    // unwinds on its own.
    rt_unwinding = 0;

    // The jump lands in the frame that called `setjmp`: the frame of the
    // function that holds the `catch` expression.
    longjmp(target->buf, 1);
}
