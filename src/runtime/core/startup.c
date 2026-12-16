// The working directory the program started in.
//
// The sandbox root is the directory the program started in, not the one it
// happens to be in when the first file is touched: a program that changes
// its working directory does not thereby widen the sandbox. The runtime
// captures the directory before the user code runs, and the platform layer
// reads it from here.
//
// The capture is a runtime service rather than a platform call because the
// platform layer is written in Mire and has no way to run code before the
// program does.

#include "runtime.h"

#if defined(__wasm__)

// A WebAssembly program has no working directory of its own: the host
// decides what the paths mean, and there is nothing to capture.
void rt_capture_startup_cwd(void) {}

const char *rt_startup_cwd(void) {
    return "";
}

// A WebAssembly program is started by a host that owns the command line, so
// there is no argc/argv pair to capture.
void rt_capture_startup_args(int32_t argc, char **argv) {
    (void)argc;
    (void)argv;
}

int32_t rt_startup_argc(void) {
    return 0;
}

char **rt_startup_argv(void) {
    return NULL;
}

#else

#include <limits.h>
#include <unistd.h>

static char g_startup_cwd[PATH_MAX];
static int g_startup_cwd_known = 0;

// The command line the program was started with. The generated entry point
// hands them over before the user code runs, so a program that asks for its
// arguments later gets the ones it was actually started with.
static int32_t g_startup_argc = 0;
static char **g_startup_argv = NULL;

// Capture the working directory. The generated entry point calls this before
// the program runs, so the value is the one the program was started in.
void rt_capture_startup_cwd(void) {
    if (g_startup_cwd_known) {
        return;
    }
    if (getcwd(g_startup_cwd, sizeof(g_startup_cwd)) == NULL) {
        g_startup_cwd[0] = '\0';
    }
    g_startup_cwd_known = 1;
}

// The working directory the program started in, or an empty string when it
// could not be captured. The value is borrowed: it belongs to the runtime.
const char *rt_startup_cwd(void) {
    if (!g_startup_cwd_known) {
        rt_capture_startup_cwd();
    }
    return g_startup_cwd;
}

// Capture the command line. The values are borrowed: they belong to the C
// runtime, which keeps them alive for the whole life of the process.
void rt_capture_startup_args(int32_t argc, char **argv) {
    g_startup_argc = argc;
    g_startup_argv = argv;
}

// How many arguments the program was started with.
int32_t rt_startup_argc(void) {
    return g_startup_argc;
}

// The arguments the program was started with, argv[0] first.
char **rt_startup_argv(void) {
    return g_startup_argv;
}

#endif
