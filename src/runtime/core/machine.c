// machine.c — the primitives the compiler's built-ins lower to.
//
// The platform layer is written in Mire, in `mire::pal`, and it asks the
// machine the same questions this file answers: what time is it, how much
// memory is there, how many processors are there, how much entropy is
// there. The difference is that this file is the runtime's own answer,
// reached through libc and nothing else.
//
// Nothing here keeps a handle, a policy or a platform decision. A clock, a
// counter and the heap are the same everywhere, and the platform layer is
// for the things that are not.

#include "runtime.h"

#include <stdio.h>
#include <string.h>
#include <time.h>

#if defined(__wasm__)

// A WebAssembly program has no clock of its own that it can read without
// asking the host, and no /proc to read. The host is asked through the
// imports the runtime already declares; until it answers, the answers are
// zero.

int64_t rt_time_now_ms(void) { return 0; }
int64_t rt_time_now_ns(void) { return 0; }
int64_t rt_time_monotonic_ns(void) { return 0; }
int64_t rt_cpu_time_ms(void) { return 0; }
int64_t rt_cpu_count(void) { return 1; }
int64_t rt_mem_total(void) { return 0; }
int64_t rt_mem_available(void) { return 0; }
int64_t rt_mem_process(void) { return 0; }
bool rt_random_fill(void *buffer, int64_t length) {
    if (!buffer || length <= 0) return false;
    memset(buffer, 0, (size_t)length);
    return true;
}

#else

#include <unistd.h>

int64_t rt_time_now_ms(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_REALTIME, &ts) != 0) return 0;
    return (int64_t)ts.tv_sec * 1000 + (int64_t)ts.tv_nsec / 1000000;
}

int64_t rt_time_now_ns(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_REALTIME, &ts) != 0) return 0;
    return (int64_t)ts.tv_sec * 1000000000LL + (int64_t)ts.tv_nsec;
}

int64_t rt_time_monotonic_ns(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return -1;
    return (int64_t)ts.tv_sec * 1000000000LL + (int64_t)ts.tv_nsec;
}

// The processor time this process has used. The clock is the one the
// kernel keeps for the process, so it counts the time the process was on a
// processor and not the time it spent waiting.
int64_t rt_cpu_time_ms(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &ts) != 0) return rt_time_now_ms();
    return (int64_t)ts.tv_sec * 1000 + (int64_t)ts.tv_nsec / 1000000;
}

int64_t rt_cpu_count(void) {
    long count = sysconf(_SC_NPROCESSORS_ONLN);
    return count > 0 ? (int64_t)count : 1;
}

// Read one number out of a file of the kernel's, in kilobytes, and answer
// it in bytes. The name of the line is what asks for the number.
static int64_t machine_meminfo(const char *path, const char *label) {
    FILE *file = fopen(path, "r");
    if (!file) return 0;
    char line[256];
    size_t label_length = strlen(label);
    int64_t value = 0;
    while (fgets(line, sizeof(line), file)) {
        if (strncmp(line, label, label_length) == 0) {
            value = (int64_t)atoll(line + label_length);
            break;
        }
    }
    fclose(file);
    return value * 1024;
}

int64_t rt_mem_total(void) {
    return machine_meminfo("/proc/meminfo", "MemTotal:");
}

int64_t rt_mem_available(void) {
    return machine_meminfo("/proc/meminfo", "MemAvailable:");
}

int64_t rt_mem_process(void) {
    return machine_meminfo("/proc/self/status", "VmRSS:");
}

// The entropy of the machine. /dev/urandom never blocks and never runs out:
// it is the kernel's pool, seeded from the interrupts of the machine.
bool rt_random_fill(void *buffer, int64_t length) {
    if (!buffer || length <= 0) return false;
    FILE *file = fopen("/dev/urandom", "r");
    if (!file) return false;
    size_t read_bytes = fread(buffer, 1, (size_t)length, file);
    fclose(file);
    return read_bytes == (size_t)length;
}

#endif

// ── The heap of the boxes ──────────────────────────────────────────────────
// A box of the language is a block of the runtime heap: `own::(x) :T`
// allocates there and the release of the box frees there. The counts are
// what let a test see a box leave the heap — a box that is released once is
// released once, not twice and not never.
static int64_t box_alloc_count = 0;
static int64_t box_free_count = 0;

void *rt_alloc(int64_t size) {
    void *ptr = rt_malloc(size);
    if (ptr) box_alloc_count++;
    return ptr;
}

void rt_free(void *ptr) {
    if (!ptr) return;
    box_free_count++;
    free(ptr);
}

int64_t rt_box_alloc_count(void) { return box_alloc_count; }

int64_t rt_box_free_count(void) { return box_free_count; }

int64_t rt_box_live_count(void) { return box_alloc_count - box_free_count; }
