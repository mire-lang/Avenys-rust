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

#else

#include <limits.h>
#include <unistd.h>

static char g_startup_cwd[PATH_MAX];
static int g_startup_cwd_known = 0;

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

#endif
