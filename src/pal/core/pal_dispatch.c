#include "pal_core.h"
#include <stdlib.h>
#include <string.h>
#include <pthread.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
#include <stdio.h>
#include <errno.h>

// ── PAL Dispatch Layer ───────────────────────────────────────
// This file implements the public ABI functions declared in pal.h.
// Each function validates the handle, extracts internal data from the
// slot table, and calls the backend ops.
//
// This is the ONLY place where the ABI surface is implemented.
// Host Adapters implement only the backend ops.

static const pal_ops_t *ops;

static int dispatch_initialized;

extern int pal_backend_register(void);

static void pal_ensure_init(void) {
    if (!dispatch_initialized) {
        dispatch_initialized = 1;
        pal_backend_register();
    }
}

// ── Init (called by Host Adapter registration) ───────────────

void pal_dispatch_set_ops(const pal_ops_t *backend_ops) {
    ops = backend_ops;
    dispatch_initialized = 1;
}

// ── Filesystem ──────────────────────────────────────────────

// A capability root resolves child paths relative to the root. An absolute
// child path tells the kernel to ignore the directory descriptor, which turns
// the capability into a filesystem-wide handle; reject it at the boundary
// rather than relying on each backend to remember. callers that genuinely
// have an absolute path open a root at that path's parent and pass a
// basename (see rt_open_sandboxed_file).
static bool pal_child_path_denied(const char *rel_path) {
    if (!rel_path) {
        errno = EINVAL;
        pal_set_error(PAL_ERR_INVALID, "missing child path");
        return true;
    }
    if (rel_path[0] == '/') {
        errno = EACCES;
        pal_set_error(PAL_ERR_PERMISSION,
                      "absolute child path denied by capability root");
        return true;
    }
    return false;
}

pal_root_t pal_root_open(const char *path) {
    pal_ensure_init();
    // A root handle is the anchor for every relative operation below it, so
    // an ungated pal_root_open("/") would hand out a capability for the whole
    // filesystem and make the relative API's confinement meaningless. Gate it
    // like every other absolute-path entry point.
    if (!pal_sbx_permit_or_error(path)) return PAL_ROOT_NULL;
    if (!ops || !ops->root_open) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return PAL_ROOT_NULL; }
    int64_t internal = ops->root_open(path);
    if (internal <= 0) { pal_set_error(pal_core_errno_map(errno), "root_open failed"); return PAL_ROOT_NULL; }
    int slot = pal_core_reserve(PAL_RES_ROOT);
    if (slot < 0) { pal_set_error(PAL_ERR_NO_MEM, "no slots"); return PAL_ROOT_NULL; }
    // Store internal in slot
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)internal;
    pal_root_t h = { .index = (uint32_t)slot, .generation = g_slots[slot].generation };
    return h;
}

void pal_root_close(pal_root_t root) {
    if (!ops || !ops->root_close) return;
    int64_t internal = (int64_t)pal_core_validate_and_get(root.index, root.generation, PAL_RES_ROOT);
    if (!internal) return;
    ops->root_close(internal);
    pal_core_release(root.index);
}

pal_file_t pal_file_open(pal_root_t root, const char *rel_path, pal_open_flags flags) {
    if (!ops || !ops->file_open) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return PAL_FILE_NULL; }
    int64_t root_internal = (int64_t)pal_core_validate_and_get(root.index, root.generation, PAL_RES_ROOT);
    if (!root_internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad root handle"); return PAL_FILE_NULL; }
    if (pal_child_path_denied(rel_path)) return PAL_FILE_NULL;
    int64_t internal = ops->file_open(root_internal, rel_path, flags);
    if (internal <= 0) { pal_set_error(pal_core_errno_map(errno), "file_open failed"); return PAL_FILE_NULL; }
    int slot = pal_core_reserve(PAL_RES_FILE);
    if (slot < 0) { pal_set_error(PAL_ERR_NO_MEM, "no slots"); return PAL_FILE_NULL; }
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)internal;
    pal_file_t h = { .index = (uint32_t)slot, .generation = g_slots[slot].generation };
    return h;
}

int64_t pal_file_read(pal_file_t file, void *buf, int64_t capacity) {
    if (!ops || !ops->file_read) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return -1; }
    int64_t internal = (int64_t)pal_core_validate_and_get(file.index, file.generation, PAL_RES_FILE);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad file handle"); return -1; }
    return ops->file_read(internal, buf, capacity);
}

int64_t pal_file_write(pal_file_t file, const void *buf, int64_t length) {
    if (!ops || !ops->file_write) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return -1; }
    int64_t internal = (int64_t)pal_core_validate_and_get(file.index, file.generation, PAL_RES_FILE);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad file handle"); return -1; }
    return ops->file_write(internal, buf, length);
}

int64_t pal_stdin_read(void *buffer, int64_t capacity) {
    pal_ensure_init();
    if (!ops || !ops->stdin_read) {
        pal_set_error(PAL_ERR_UNSUPPORTED, "standard input is unavailable");
        return -1;
    }
    if (!buffer || capacity < 0) {
        pal_set_error(PAL_ERR_INVALID, "invalid standard input buffer");
        return -1;
    }
    return ops->stdin_read(buffer, capacity);
}

int64_t pal_stdin_available(void) {
    pal_ensure_init();
    if (!ops || !ops->stdin_available) return -1;
    return ops->stdin_available();
}

int64_t pal_stdin_wait(int64_t timeout_ms) {
    pal_ensure_init();
    if (!ops || !ops->stdin_wait) return -1;
    return ops->stdin_wait(timeout_ms);
}

int64_t pal_stdin_is_tty(void) {
    pal_ensure_init();
    if (!ops || !ops->stdin_is_tty) return -1;
    return ops->stdin_is_tty();
}

int64_t pal_tty_read_line(char *buffer, int64_t capacity) {
    pal_ensure_init();
    if (!buffer || capacity <= 0) {
        pal_set_error(PAL_ERR_INVALID, "invalid controlling terminal buffer");
        return -1;
    }
    if (!ops || !ops->tty_read_line) {
        pal_set_error(PAL_ERR_UNSUPPORTED, "controlling terminal input is unavailable");
        return -1;
    }
    int64_t length = ops->tty_read_line(buffer, capacity);
    if (length < 0) {
        pal_set_error(pal_core_errno_map(errno), "controlling terminal read failed");
        return -1;
    }
    if (length >= capacity) {
        pal_set_error(PAL_ERR_IO, "controlling terminal backend exceeded buffer capacity");
        return -1;
    }
    buffer[length] = '\0';
    return length;
}

int64_t pal_stdio_write(int64_t selector, const void *buffer, int64_t length) {
    pal_ensure_init();
    if (!ops || !ops->stdio_write) {
        pal_set_error(PAL_ERR_UNSUPPORTED, "standard output is unavailable");
        return -1;
    }
    if ((!buffer && length != 0) || length < 0) {
        pal_set_error(PAL_ERR_INVALID, "invalid standard output buffer");
        return -1;
    }
    return ops->stdio_write(selector == 2 ? 2 : 1, buffer, length);
}

int64_t pal_stdio_error(int64_t selector) {
    pal_ensure_init();
    if (!ops || !ops->stdio_error) return -1;
    return ops->stdio_error(selector == 2 ? 2 : 1);
}

int64_t pal_stdio_clear_error(int64_t selector) {
    pal_ensure_init();
    if (!ops || !ops->stdio_clear_error) return -1;
    return ops->stdio_clear_error(selector == 2 ? 2 : 1);
}

_Noreturn void pal_process_exit(int status_code) {
    exit(status_code);
}

int64_t pal_file_seek(pal_file_t file, int64_t offset, pal_seek_from_t from) {
    if (!ops || !ops->file_seek) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return -1; }
    int64_t internal = (int64_t)pal_core_validate_and_get(file.index, file.generation, PAL_RES_FILE);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad file handle"); return -1; }
    return ops->file_seek(internal, offset, from);
}

bool pal_file_stat(pal_file_t file, pal_stat_t *out) {
    if (!ops || !ops->file_stat) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return false; }
    int64_t internal = (int64_t)pal_core_validate_and_get(file.index, file.generation, PAL_RES_FILE);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad file handle"); return false; }
    return ops->file_stat(internal, out);
}

int64_t pal_file_size(pal_file_t file) {
    if (!ops || !ops->file_size) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return -1; }
    int64_t internal = (int64_t)pal_core_validate_and_get(file.index, file.generation, PAL_RES_FILE);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad file handle"); return -1; }
    return ops->file_size(internal);
}

pal_file_t pal_file_clone(pal_file_t file) {
    if (!ops || !ops->file_clone) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return PAL_FILE_NULL; }
    int64_t internal = (int64_t)pal_core_validate_and_get(file.index, file.generation, PAL_RES_FILE);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad file handle"); return PAL_FILE_NULL; }
    int64_t cloned = ops->file_clone(internal);
    if (cloned <= 0) return PAL_FILE_NULL;
    int slot = pal_core_reserve(PAL_RES_FILE);
    if (slot < 0) return PAL_FILE_NULL;
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)cloned;
    pal_file_t h = { .index = (uint32_t)slot, .generation = g_slots[slot].generation };
    return h;
}

void pal_file_close(pal_file_t file) {
    if (!ops || !ops->file_close) return;
    int64_t internal = (int64_t)pal_core_validate_and_get(file.index, file.generation, PAL_RES_FILE);
    if (!internal) return;
    ops->file_close(internal);
    pal_core_release(file.index);
}

// ── Directory ────────────────────────────────────────────────

pal_dir_t pal_dir_open(pal_root_t root, const char *rel_path) {
    if (!ops || !ops->dir_open) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return PAL_DIR_NULL; }
    int64_t root_internal = (int64_t)pal_core_validate_and_get(root.index, root.generation, PAL_RES_ROOT);
    if (!root_internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad root handle"); return PAL_DIR_NULL; }
    if (pal_child_path_denied(rel_path)) return PAL_DIR_NULL;
    int64_t internal = ops->dir_open(root_internal, rel_path);
    if (internal <= 0) { pal_set_error(pal_core_errno_map(errno), "dir_open failed"); return PAL_DIR_NULL; }
    int slot = pal_core_reserve(PAL_RES_DIR);
    if (slot < 0) return PAL_DIR_NULL;
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)internal;
    pal_dir_t h = { .index = (uint32_t)slot, .generation = g_slots[slot].generation };
    return h;
}

pal_dir_entry_t pal_dir_next(pal_dir_t dir) {
    pal_dir_entry_t entry = {0};
    if (!ops || !ops->dir_next) return entry;
    int64_t internal = (int64_t)pal_core_validate_and_get(dir.index, dir.generation, PAL_RES_DIR);
    if (!internal) return entry;
    ops->dir_next(internal, &entry);
    return entry;
}

void pal_dir_next_into(pal_dir_t dir, pal_dir_entry_t *out) {
    if (!out) return;
    memset(out, 0, sizeof(pal_dir_entry_t));
    if (!ops || !ops->dir_next) return;
    int64_t internal = (int64_t)pal_core_validate_and_get(dir.index, dir.generation, PAL_RES_DIR);
    if (!internal) return;
    ops->dir_next(internal, out);
}

int64_t pal_dir_next_name(pal_dir_t dir, char *out, int64_t cap) {
    if (!out || cap <= 0) return -1;
    out[0] = '\0';
    if (!ops || !ops->dir_next) return -1;
    int64_t internal = (int64_t)pal_core_validate_and_get(dir.index, dir.generation, PAL_RES_DIR);
    if (!internal) return -1;
    pal_dir_entry_t entry = {0};
    ops->dir_next(internal, &entry);
    if (entry.name[0] == '\0') return 0;
    int64_t len = strlen(entry.name);
    if (len >= cap) len = cap - 1;
    memcpy(out, entry.name, len);
    out[len] = '\0';
    return len;
}

void pal_dir_close(pal_dir_t dir) {
    if (!ops || !ops->dir_close) return;
    int64_t internal = (int64_t)pal_core_validate_and_get(dir.index, dir.generation, PAL_RES_DIR);
    if (!internal) return;
    ops->dir_close(internal);
    pal_core_release(dir.index);
}

// Capability-based single-entry removal relative to a root handle.
// The backend resolves the parent directory inside the sandbox and unlinks the
// basename without following a trailing symlink. Precise error codes are set by
// the backend via pal_set_error (PAL_ERR_NOT_EMPTY for a non-empty directory).
bool pal_root_remove(pal_root_t root, const char *rel_path) {
    if (!ops || !ops->root_remove) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return false; }
    int64_t root_internal = (int64_t)pal_core_validate_and_get(root.index, root.generation, PAL_RES_ROOT);
    if (!root_internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad root handle"); return false; }
    if (pal_child_path_denied(rel_path)) return false;
    return ops->root_remove(root_internal, rel_path);
}

// ── Process ──────────────────────────────────────────────────

// Resolve an optional channel handle: {0,0} (PAL_CHANNEL_NULL) means
// "no pipe" and yields 0; any other handle must validate as a channel.
static int64_t pal_dispatch_optional_channel(pal_channel_t ch) {
    if (ch.index == 0 && ch.generation == 0) return 0;
    return (int64_t)pal_core_validate_and_get(ch.index, ch.generation, PAL_RES_CHANNEL);
}

pal_process_t pal_proc_create(const char **argv, pal_spawn_flags flags,
                            pal_channel_t stdin_ch, pal_channel_t stdout_ch,
                            pal_channel_t stderr_ch) {
    return pal_proc_create_in_directory(argv, NULL, flags, stdin_ch, stdout_ch,
                                         stderr_ch);
}

pal_process_t pal_proc_create_in_directory(const char **argv,
                                           const char *working_directory,
                                           pal_spawn_flags flags,
                                           pal_channel_t stdin_ch,
                                           pal_channel_t stdout_ch,
                                           pal_channel_t stderr_ch) {
    pal_ensure_init();
    if (!ops || !ops->proc_create) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return PAL_PROCESS_NULL; }
    if (working_directory && working_directory[0] != '\0' &&
        !pal_sbx_permit_or_error(working_directory)) return PAL_PROCESS_NULL;
    int64_t stdin_internal = pal_dispatch_optional_channel(stdin_ch);
    if (!stdin_internal && !(stdin_ch.index == 0 && stdin_ch.generation == 0)) {
        pal_set_error(PAL_ERR_INVALID_HANDLE, "bad stdin channel"); return PAL_PROCESS_NULL;
    }
    int64_t stdout_internal = pal_dispatch_optional_channel(stdout_ch);
    if (!stdout_internal && !(stdout_ch.index == 0 && stdout_ch.generation == 0)) {
        pal_set_error(PAL_ERR_INVALID_HANDLE, "bad stdout channel"); return PAL_PROCESS_NULL;
    }
    int64_t stderr_internal = pal_dispatch_optional_channel(stderr_ch);
    if (!stderr_internal && !(stderr_ch.index == 0 && stderr_ch.generation == 0)) {
        pal_set_error(PAL_ERR_INVALID_HANDLE, "bad stderr channel"); return PAL_PROCESS_NULL;
    }
    bool capture_stdout = (flags & PAL_SPAWN_CAPTURE_STDOUT) != 0 || stdout_internal != 0;
    bool capture_stderr = (flags & PAL_SPAWN_CAPTURE_STDERR) != 0 || stderr_internal != 0;
    bool merge_stderr = (flags & PAL_SPAWN_MERGE_STDERR) != 0;
    if (merge_stderr && (!capture_stdout || capture_stderr)) {
        pal_set_error(PAL_ERR_INVALID,
                      "merged stderr requires captured stdout and no separate stderr channel");
        return PAL_PROCESS_NULL;
    }
    int64_t internal = ops->proc_create(argv, working_directory, flags,
                                        stdin_internal, stdout_internal,
                                        stderr_internal);
    if (internal <= 0) { pal_set_error(pal_core_errno_map(errno), "proc_create failed"); return PAL_PROCESS_NULL; }
    int slot = pal_core_reserve(PAL_RES_PROCESS);
    if (slot < 0) return PAL_PROCESS_NULL;
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)internal;
    pal_process_t h = { .index = (uint32_t)slot, .generation = g_slots[slot].generation };
    return h;
}

int64_t pal_proc_wait(pal_process_t proc) {
    if (!ops || !ops->proc_wait) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return -1; }
    int64_t internal = (int64_t)pal_core_validate_and_get(proc.index, proc.generation, PAL_RES_PROCESS);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad process handle"); return -1; }
    return ops->proc_wait(internal);
}

bool pal_proc_kill(pal_process_t proc) {
    if (!ops || !ops->proc_kill) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return false; }
    int64_t internal = (int64_t)pal_core_validate_and_get(proc.index, proc.generation, PAL_RES_PROCESS);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad process handle"); return false; }
    return ops->proc_kill(internal);
}

pal_channel_t pal_proc_stdin(pal_process_t proc) {
    pal_channel_t ch = PAL_CHANNEL_NULL;
    if (!ops || !ops->proc_stdin) return ch;
    int64_t internal = (int64_t)pal_core_validate_and_get(proc.index, proc.generation, PAL_RES_PROCESS);
    if (!internal) return ch;
    int64_t ch_internal = ops->proc_stdin(internal);
    if (ch_internal <= 0) return ch;
    int slot = pal_core_reserve(PAL_RES_CHANNEL);
    if (slot < 0) return ch;
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)ch_internal;
    ch.index = (uint32_t)slot;
    ch.generation = g_slots[slot].generation;
    return ch;
}

pal_channel_t pal_proc_stdout(pal_process_t proc) {
    pal_channel_t ch = PAL_CHANNEL_NULL;
    if (!ops || !ops->proc_stdout) return ch;
    int64_t internal = (int64_t)pal_core_validate_and_get(proc.index, proc.generation, PAL_RES_PROCESS);
    if (!internal) return ch;
    int64_t ch_internal = ops->proc_stdout(internal);
    if (ch_internal <= 0) return ch;
    int slot = pal_core_reserve(PAL_RES_CHANNEL);
    if (slot < 0) return ch;
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)ch_internal;
    ch.index = (uint32_t)slot;
    ch.generation = g_slots[slot].generation;
    return ch;
}

pal_channel_t pal_proc_stderr(pal_process_t proc) {
    pal_channel_t ch = PAL_CHANNEL_NULL;
    if (!ops || !ops->proc_stderr) return ch;
    int64_t internal = (int64_t)pal_core_validate_and_get(proc.index, proc.generation, PAL_RES_PROCESS);
    if (!internal) return ch;
    int64_t ch_internal = ops->proc_stderr(internal);
    if (ch_internal <= 0) return ch;
    int slot = pal_core_reserve(PAL_RES_CHANNEL);
    if (slot < 0) return ch;
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)ch_internal;
    ch.index = (uint32_t)slot;
    ch.generation = g_slots[slot].generation;
    return ch;
}

pal_process_t pal_proc_transfer(pal_process_t proc) {
    if (pal_core_validate_and_get(proc.index, proc.generation, PAL_RES_PROCESS)) {
        pal_core_transfer(proc.index);
    }
    return proc;
}

void pal_proc_close(pal_process_t proc) {
    if (!ops || !ops->proc_close) return;
    int64_t internal = (int64_t)pal_core_validate_and_get(proc.index, proc.generation, PAL_RES_PROCESS);
    if (!internal) return;
    ops->proc_close(internal);
    pal_core_release(proc.index);
}

// ── Networking ───────────────────────────────────────────────

pal_socket_t pal_socket_connect(const char *host, uint16_t port, pal_socket_flags flags) {
    if (!ops || !ops->socket_connect) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return PAL_SOCKET_NULL; }
    int64_t internal = ops->socket_connect(host, port, flags);
    if (internal <= 0) { pal_set_error(pal_core_errno_map(errno), "connect failed"); return PAL_SOCKET_NULL; }
    int slot = pal_core_reserve(PAL_RES_SOCKET);
    if (slot < 0) return PAL_SOCKET_NULL;
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)internal;
    pal_socket_t h = { .index = (uint32_t)slot, .generation = g_slots[slot].generation };
    return h;
}

pal_listener_t pal_listener_bind(uint16_t port, pal_socket_flags flags) {
    if (!ops || !ops->listener_bind) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return PAL_LISTENER_NULL; }
    int64_t internal = ops->listener_bind(port, flags);
    if (internal <= 0) { pal_set_error(pal_core_errno_map(errno), "bind failed"); return PAL_LISTENER_NULL; }
    int slot = pal_core_reserve(PAL_RES_LISTENER);
    if (slot < 0) return PAL_LISTENER_NULL;
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)internal;
    pal_listener_t h = { .index = (uint32_t)slot, .generation = g_slots[slot].generation };
    return h;
}

pal_socket_t pal_unix_connect(const char *path, pal_socket_flags flags) {
    if (!ops || !ops->unix_connect) {
        pal_set_error(PAL_ERR_UNSUPPORTED, "Unix sockets unavailable");
        return PAL_SOCKET_NULL;
    }
    if (flags != PAL_SOCKET_UNIX_STREAM) {
        pal_set_error(PAL_ERR_INVALID, "unsupported Unix socket flags");
        return PAL_SOCKET_NULL;
    }
    int64_t internal = ops->unix_connect(path, flags);
    if (internal <= 0) {
        pal_set_error(pal_core_errno_map(errno), "Unix socket connect failed");
        return PAL_SOCKET_NULL;
    }
    int slot = pal_core_reserve(PAL_RES_SOCKET);
    if (slot < 0) {
        ops->socket_close(internal);
        return PAL_SOCKET_NULL;
    }
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)internal;
    return (pal_socket_t){ .index = (uint32_t)slot, .generation = g_slots[slot].generation };
}

pal_listener_t pal_unix_bind(const char *path, pal_socket_flags flags) {
    if (!ops || !ops->unix_bind) {
        pal_set_error(PAL_ERR_UNSUPPORTED, "Unix sockets unavailable");
        return PAL_LISTENER_NULL;
    }
    if (flags != PAL_SOCKET_UNIX_STREAM) {
        pal_set_error(PAL_ERR_INVALID, "unsupported Unix socket flags");
        return PAL_LISTENER_NULL;
    }
    int64_t internal = ops->unix_bind(path, flags);
    if (internal <= 0) {
        pal_set_error(pal_core_errno_map(errno), "Unix socket bind failed");
        return PAL_LISTENER_NULL;
    }
    int slot = pal_core_reserve(PAL_RES_LISTENER);
    if (slot < 0) {
        ops->listener_close(internal);
        return PAL_LISTENER_NULL;
    }
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)internal;
    return (pal_listener_t){ .index = (uint32_t)slot, .generation = g_slots[slot].generation };
}

pal_socket_t pal_listener_accept(pal_listener_t listener) {
    if (!ops || !ops->listener_accept) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return PAL_SOCKET_NULL; }
    int64_t internal = (int64_t)pal_core_validate_and_get(listener.index, listener.generation, PAL_RES_LISTENER);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad handle"); return PAL_SOCKET_NULL; }
    int64_t accepted = ops->listener_accept(internal);
    if (accepted <= 0) { pal_set_error(pal_core_errno_map(errno), "accept failed"); return PAL_SOCKET_NULL; }
    int slot = pal_core_reserve(PAL_RES_SOCKET);
    if (slot < 0) return PAL_SOCKET_NULL;
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)accepted;
    pal_socket_t h = { .index = (uint32_t)slot, .generation = g_slots[slot].generation };
    return h;
}

int64_t pal_socket_send(pal_socket_t sock, const void *buf, int64_t length) {
    if (!ops || !ops->socket_send) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return -1; }
    int64_t internal = (int64_t)pal_core_validate_and_get(sock.index, sock.generation, PAL_RES_SOCKET);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad handle"); return -1; }
    return ops->socket_send(internal, buf, length);
}

int64_t pal_socket_recv(pal_socket_t sock, void *buf, int64_t capacity) {
    if (!ops || !ops->socket_recv) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return -1; }
    int64_t internal = (int64_t)pal_core_validate_and_get(sock.index, sock.generation, PAL_RES_SOCKET);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad handle"); return -1; }
    return ops->socket_recv(internal, buf, capacity);
}

int64_t pal_listener_send(pal_listener_t listener, const void *buf, int64_t length) {
    if (!ops || !ops->listener_send) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return -1; }
    int64_t internal = (int64_t)pal_core_validate_and_get(listener.index, listener.generation, PAL_RES_LISTENER);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad listener handle"); return -1; }
    return ops->listener_send(internal, buf, length);
}

int64_t pal_listener_recv(pal_listener_t listener, void *buf, int64_t capacity) {
    if (!ops || !ops->listener_recv) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return -1; }
    int64_t internal = (int64_t)pal_core_validate_and_get(listener.index, listener.generation, PAL_RES_LISTENER);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad listener handle"); return -1; }
    return ops->listener_recv(internal, buf, capacity);
}

void pal_socket_close(pal_socket_t sock) {
    if (!ops || !ops->socket_close) return;
    int64_t internal = (int64_t)pal_core_validate_and_get(sock.index, sock.generation, PAL_RES_SOCKET);
    if (!internal) return;
    ops->socket_close(internal);
    pal_core_release(sock.index);
}

void pal_listener_close(pal_listener_t listener) {
    if (!ops || !ops->listener_close) return;
    int64_t internal = (int64_t)pal_core_validate_and_get(listener.index, listener.generation, PAL_RES_LISTENER);
    if (!internal) return;
    ops->listener_close(internal);
    pal_core_release(listener.index);
}

// ── Channels ─────────────────────────────────────────────────

pal_channel_t pal_channel_create(void) {
    if (!ops || !ops->channel_create) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return PAL_CHANNEL_NULL; }
    int64_t internal = ops->channel_create();
    if (internal <= 0) { pal_set_error(pal_core_errno_map(errno), "channel_create failed"); return PAL_CHANNEL_NULL; }
    int slot = pal_core_reserve(PAL_RES_CHANNEL);
    if (slot < 0) return PAL_CHANNEL_NULL;
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)internal;
    pal_channel_t h = { .index = (uint32_t)slot, .generation = g_slots[slot].generation };
    return h;
}

int64_t pal_channel_send(pal_channel_t ch, const void *buf, int64_t length) {
    if (!ops || !ops->channel_send) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return -1; }
    int64_t internal = (int64_t)pal_core_validate_and_get(ch.index, ch.generation, PAL_RES_CHANNEL);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad handle"); return -1; }
    return ops->channel_send(internal, buf, length);
}

pal_bytes_t pal_channel_recv(pal_channel_t ch) {
    pal_bytes_t result = {0};
    if (!ops || !ops->channel_recv) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return result; }
    int64_t internal = (int64_t)pal_core_validate_and_get(ch.index, ch.generation, PAL_RES_CHANNEL);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad handle"); return result; }
    ops->channel_recv(internal, &result);
    return result;
}

int64_t pal_channel_wait(pal_channel_t ch, int64_t timeout_ms) {
    if (!ops || !ops->channel_wait) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return -1; }
    int64_t internal = (int64_t)pal_core_validate_and_get(ch.index, ch.generation, PAL_RES_CHANNEL);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad handle"); return -1; }
    return ops->channel_wait(internal, timeout_ms);
}

// Hand a channel over to the calling thread. A resource belongs to the thread
// that opened it, so a thread that reads from a pipe another thread created
// has to take ownership first.
pal_channel_t pal_channel_transfer(pal_channel_t ch) {
    if (pal_core_validate_and_get(ch.index, ch.generation, PAL_RES_CHANNEL)) {
        pal_core_transfer(ch.index);
    }
    return ch;
}

void pal_channel_close(pal_channel_t ch) {
    if (!ops || !ops->channel_close) return;
    int64_t internal = (int64_t)pal_core_validate_and_get(ch.index, ch.generation, PAL_RES_CHANNEL);
    if (!internal) return;
    ops->channel_close(internal);
    pal_core_release(ch.index);
}

// ── Crypto ───────────────────────────────────────────────────

pal_secret_t pal_secret_create(pal_crypto_algorithm_t algorithm) {
    if (!ops || !ops->secret_create) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return PAL_SECRET_NULL; }
    int64_t internal = ops->secret_create(algorithm);
    if (internal <= 0) { pal_set_error(pal_core_errno_map(errno), "secret_create failed"); return PAL_SECRET_NULL; }
    int slot = pal_core_reserve(PAL_RES_SECRET);
    if (slot < 0) return PAL_SECRET_NULL;
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)internal;
    pal_secret_t h = { .index = (uint32_t)slot, .generation = g_slots[slot].generation };
    return h;
}

pal_pubkey_t pal_secret_export_public(pal_secret_t secret) {
    if (!ops || !ops->secret_export_public) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return PAL_PUBKEY_NULL; }
    int64_t internal = (int64_t)pal_core_validate_and_get(secret.index, secret.generation, PAL_RES_SECRET);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad secret handle"); return PAL_PUBKEY_NULL; }
    int64_t pk = ops->secret_export_public(internal);
    if (pk <= 0) return PAL_PUBKEY_NULL;
    int slot = pal_core_reserve(PAL_RES_PUBKEY);
    if (slot < 0) return PAL_PUBKEY_NULL;
    extern pal_slot_t g_slots[];
    g_slots[slot].internal = (void *)pk;
    pal_pubkey_t h = { .index = (uint32_t)slot, .generation = g_slots[slot].generation };
    return h;
}

int64_t pal_secret_sign(pal_secret_t secret, const void *msg, int64_t msg_len,
                         void *buf, int64_t capacity) {
    if (!ops || !ops->secret_sign) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return -1; }
    int64_t internal = (int64_t)pal_core_validate_and_get(secret.index, secret.generation, PAL_RES_SECRET);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad secret handle"); return -1; }
    return ops->secret_sign(internal, msg, msg_len, buf, capacity);
}

bool pal_pubkey_verify(pal_pubkey_t pubkey, const void *msg, int64_t msg_len,
                        const void *sig, int64_t sig_len) {
    if (!ops || !ops->pubkey_verify) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return false; }
    int64_t internal = (int64_t)pal_core_validate_and_get(pubkey.index, pubkey.generation, PAL_RES_PUBKEY);
    if (!internal) { pal_set_error(PAL_ERR_INVALID_HANDLE, "bad pubkey handle"); return false; }
    return ops->pubkey_verify(internal, msg, msg_len, sig, sig_len);
}

void pal_secret_close(pal_secret_t secret) {
    if (!ops || !ops->secret_close) return;
    int64_t internal = (int64_t)pal_core_validate_and_get(secret.index, secret.generation, PAL_RES_SECRET);
    if (!internal) return;
    ops->secret_close(internal);
    pal_core_release(secret.index);
}

void pal_pubkey_free(pal_pubkey_t pubkey) {
    if (!ops || !ops->pubkey_close) return;
    int64_t internal = (int64_t)pal_core_validate_and_get(pubkey.index, pubkey.generation, PAL_RES_PUBKEY);
    if (!internal) return;
    ops->pubkey_close(internal);
    pal_core_release(pubkey.index);
}

// ── Stateless Services ───────────────────────────────────────

int64_t pal_time_now_ms(void) {
    if (!ops || !ops->time_now_ms) return 0;
    return ops->time_now_ms();
}

int64_t pal_time_now_ns(void) {
    if (!ops || !ops->time_now_ns) return 0;
    return ops->time_now_ns();
}

int64_t pal_time_monotonic_ns(void) {
    if (!ops || !ops->time_monotonic_ns) return -1;
    return ops->time_monotonic_ns();
}

int64_t pal_cpu_count(void) {
    if (!ops || !ops->cpu_count) return 0;
    return ops->cpu_count();
}

int64_t pal_mem_total(void) {
    if (!ops || !ops->mem_total) return 0;
    return ops->mem_total();
}

int64_t pal_mem_available(void) {
    if (!ops || !ops->mem_available) return 0;
    return ops->mem_available();
}

int64_t pal_mem_process(void) {
    if (!ops || !ops->mem_process) return 0;
    return ops->mem_process();
}

bool pal_random_fill(void *buf, int64_t length) {
    if (!ops || !ops->random_fill) { pal_set_error(PAL_ERR_UNSUPPORTED, "no backend"); return false; }
    return ops->random_fill(buf, length);
}

// ── Thread (legacy runtime compatibility) ─────────────────────

int64_t pal_thread_spawn(void *(*start)(void *), void *arg) {
    pthread_t tid;
    if (pthread_create(&tid, NULL, start, arg) != 0) return -1;
    return (int64_t)tid;
}

int64_t pal_thread_join(int64_t tid, void *ret_storage) {
    void *retval = NULL;
    if (pthread_join((pthread_t)tid, &retval) != 0) return -1;
    if (ret_storage) { *(void **)ret_storage = retval; }
    return 0;
}

// ── Memory ───────────────────────────────────────────────────

void *pal_alloc(int64_t size) {
    if (size <= 0) return NULL;
    return malloc((size_t)size);
}

void pal_free(void *ptr) {
    free(ptr);
}

void *pal_realloc(void *ptr, int64_t new_size) {
    if (new_size <= 0) return NULL;
    return realloc(ptr, (size_t)new_size);
}

void *pal_memory_reserve(int64_t size) {
    pal_ensure_init();
    if (size <= 0) {
        pal_set_error(PAL_ERR_INVALID, "invalid virtual memory reservation size");
        return NULL;
    }
    if (!ops || !ops->memory_reserve) {
        pal_set_error(PAL_ERR_UNSUPPORTED, "virtual memory reservation is unavailable");
        return NULL;
    }
    void *region = ops->memory_reserve(size);
    if (!region) pal_set_error(pal_core_errno_map(errno), "virtual memory reservation failed");
    return region;
}

bool pal_memory_release(void *region, int64_t size) {
    pal_ensure_init();
    if (!region || size <= 0) {
        pal_set_error(PAL_ERR_INVALID, "invalid virtual memory region");
        return false;
    }
    if (!ops || !ops->memory_release) {
        pal_set_error(PAL_ERR_UNSUPPORTED, "virtual memory release is unavailable");
        return false;
    }
    if (!ops->memory_release(region, size)) {
        pal_set_error(pal_core_errno_map(errno), "virtual memory release failed");
        return false;
    }
    return true;
}

void *pal_secure_alloc(int64_t size) {
    if (size <= 0) return NULL;
    if ((uint64_t)size > SIZE_MAX - sizeof(size_t)) return NULL;
    size_t total = sizeof(size_t) + (size_t)size;
    size_t *header = malloc(total);
    if (!header) return NULL;
    *header = (size_t)size;
    void *payload = header + 1;
    memset(payload, 0, (size_t)size);
    return payload;
}

void pal_secure_free(void *ptr) {
    if (!ptr) return;
    size_t *header = ((size_t *)ptr) - 1;
    size_t size = *header;
    volatile unsigned char *bytes = (volatile unsigned char *)header;
    for (size_t i = 0; i < sizeof(*header) + size; i++) bytes[i] = 0;
    free(header);
}

// ══ UNSANDBOXED ── absolute-path filesystem operations ────────
// See pal.h for the capability-model warning. Only compiled when
// PAL_ALLOW_UNSANDBOXED is set (default on for runtime compat).
#if PAL_ALLOW_UNSANDBOXED

bool pal_fs_exists(const char *path) {
    if (!pal_sbx_permit(path)) return false;
    struct stat st;
    return stat(path, &st) == 0;
}

bool pal_fs_mkdir(const char *path) {
    if (!pal_sbx_permit_or_error(path)) return false;
    return mkdir(path, 0755) == 0;
}

bool pal_fs_rmdir(const char *path) {
    if (!pal_sbx_permit_or_error(path)) return false;
    return rmdir(path) == 0;
}

bool pal_fs_unlink(const char *path) {
    if (!pal_sbx_permit_or_error(path)) return false;
    return unlink(path) == 0;
}

// Single-entry removal by absolute path (file, symlink, or empty dir) with
// precise error codes. Recursive removal is host composition, not PAL.
bool pal_fs_remove(const char *path) {
    if (!path || path[0] == '\0') {
        pal_set_error(PAL_ERR_INVALID, "null or empty path");
        return false;
    }
    if (!pal_sbx_permit_or_error(path)) return false;
    if (remove(path) == 0) return true;
    pal_set_error(pal_core_errno_map(errno), "remove failed");
    return false;
}

// [PAL-OWNED] malloc'd NUL-terminated string; caller MUST pal_free().
// Returns NULL on error (never a string literal — a literal cannot be freed).
const char *pal_fs_read_file(const char *path) {
    if (!path) return NULL;
    if (!pal_sbx_permit_or_error(path)) return NULL;
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    fseek(f, 0, SEEK_END);
    long len = ftell(f);
    fseek(f, 0, SEEK_SET);
    if (len <= 0) { fclose(f); return NULL; }
    char *buf = malloc((size_t)len + 1);
    if (!buf) { fclose(f); return NULL; }
    size_t n = fread(buf, 1, (size_t)len, f);
    buf[n] = '\0';
    fclose(f);
    return buf;
}

#endif // PAL_ALLOW_UNSANDBOXED

// ── Environment ──────────────────────────────────────────────

static MIRE_TLS char g_cwd_buf[4096];

const char *pal_env_cwd(void) {
    if (getcwd(g_cwd_buf, sizeof(g_cwd_buf))) {
        return g_cwd_buf;
    }
    return NULL;
}

const char *pal_env_get(const char *name) {
    /* The Mire env API returns a borrowed string reference. A missing
       environment variable must therefore be represented by an empty string,
       never NULL; callers are allowed to compare and concatenate the result. */
    static const char empty[] = "";
    if (!name) return empty;
    const char *value = getenv(name);
    return value ? value : empty;
}

// ══ Legacy Shell ────────────────────────────────────────────────
#if PAL_ALLOW_LEGACY_SHELL

int64_t pal_proc_system(const char *cmd) {
    if (!ops || !ops->proc_system) return -1;
    return ops->proc_system(cmd);
}

int64_t pal_proc_capture(const char *cmd, void *buf, int64_t capacity) {
    if (!ops || !ops->proc_capture) return 0;
    return ops->proc_capture(cmd, buf, capacity);
}

const char *pal_proc_capture_output(const char *cmd) {
    if (!ops || !ops->proc_capture_output) return NULL;
    return ops->proc_capture_output(cmd);
}

#endif // PAL_ALLOW_LEGACY_SHELL

// ── Runtime-gated shell ─────────────────────────────────────────
// Unlike the compile-time-gated functions above, this one is always compiled:
// the decision to expose it is a RUNTIME policy, not a build flag, so that a
// program can be deployed once and decide per call site. The default is deny.
//
// A shell takes a string, so every metacharacter in it is a command
// injection surface. That is the point of the symbol, and it is why it is
// gated rather than simply removed: a shell is a real capability that some
// programs genuinely need, and the useful question is who decided to grant
// it, not whether it exists.
//
// Calling this requires an open unsafe scope on the calling thread
// (pal_sbx_set_unsafe(1)). Without one it is denied and the reason is
// reported through the normal error surface.

static MIRE_TLS int64_t t_shell_status = -1;

int64_t pal_proc_shell_status(void) { return t_shell_status; }

char *pal_proc_shell(const char *command) {
    t_shell_status = -1;
    if (!command || command[0] == '\0') {
        pal_set_error(PAL_ERR_INVALID, "null or empty shell command");
        return NULL;
    }
    if (pal_sbx_unsafe_depth() <= 0) {
        pal_set_error(PAL_ERR_PERMISSION,
                      "proc::shell requires an explicit unsafe scope "
                      "(open it with fs::unsafe::enter, close it with fs::unsafe::exit)");
        return NULL;
    }

    int fds[2];
    if (pipe(fds) != 0) {
        pal_set_error(pal_core_errno_map(errno), "pipe failed");
        return NULL;
    }

    pid_t pid = fork();
    if (pid < 0) {
        close(fds[0]);
        close(fds[1]);
        pal_set_error(pal_core_errno_map(errno), "fork failed");
        return NULL;
    }

    if (pid == 0) {
        // Child: stdout and stderr both land in the capture pipe so that a
        // failing command's diagnostics are not silently lost.
        close(fds[0]);
        dup2(fds[1], STDOUT_FILENO);
        dup2(fds[1], STDERR_FILENO);
        close(fds[1]);
        // -c means "this argument is a command", not "this argument is an
        // option"; without it a command starting with - would be eaten.
        execl("/bin/sh", "sh", "-c", command, (char *)NULL);
        _exit(127);
    }

    close(fds[1]);
    char *buf = NULL;
    size_t cap = 0, n = 0;
    for (;;) {
        if (n + 4096 + 1 > cap) {
            size_t ncap = cap ? cap * 2 : 8192;
            char *grown = realloc(buf, ncap);
            if (!grown) { free(buf); close(fds[0]); waitpid(pid, NULL, 0); return NULL; }
            buf = grown;
            cap = ncap;
        }
        ssize_t got = read(fds[0], buf + n, 4096);
        if (got < 0) {
            if (errno == EINTR) continue;
            free(buf);
            close(fds[0]);
            waitpid(pid, NULL, 0);
            return NULL;
        }
        if (got == 0) break;
        n += (size_t)got;
    }
    close(fds[0]);
    if (!buf) {
        buf = malloc(1);
        if (!buf) { waitpid(pid, NULL, 0); return NULL; }
    }
    buf[n] = '\0';

    int status = 0;
    waitpid(pid, &status, 0);
    if (WIFEXITED(status)) {
        t_shell_status = WEXITSTATUS(status);
    } else if (WIFSIGNALED(status)) {
        t_shell_status = 128 + WTERMSIG(status);
    } else {
        t_shell_status = -1;
    }
    return buf; // [PAL-OWNED] caller must pal_free()
}

int64_t pal_proc_wait_pid(int64_t pid) {
    if (pid <= 0) return -1;
    int status = 0;
    int ret = waitpid((pid_t)pid, &status, 0);
    if (ret < 0) return -1;
    if (WIFEXITED(status)) return WEXITSTATUS(status);
    return -1;
}

// ── Extended Stateless Services ──────────────────────

int64_t pal_cpu_time_ms(void) {
    if (!ops || !ops->cpu_time_ms) return 0;
    return ops->cpu_time_ms();
}

const char *pal_cpu_snapshot(void) {
    if (!ops || !ops->cpu_snapshot) return "";
    return ops->cpu_snapshot();
}

const char *pal_mem_format(int64_t bytes) {
    if (!ops || !ops->mem_format) return "";
    return ops->mem_format(bytes);
}

int64_t pal_time_mark(void) {
    if (!ops || !ops->time_mark) return pal_time_now_ms();
    return ops->time_mark();
}

int64_t pal_time_unix_ms(void) {
    if (!ops || !ops->time_unix_ms) return pal_time_now_ms();
    return ops->time_unix_ms();
}

int64_t pal_time_unix_ns(void) {
    if (!ops || !ops->time_unix_ns) return pal_time_now_ns();
    return ops->time_unix_ns();
}

int64_t pal_mem_process_bytes(void) {
    if (!ops || !ops->mem_process_bytes) return pal_mem_process();
    return ops->mem_process_bytes();
}

// ── Extended Process ─────────────────────────────────

bool pal_proc_exists(int64_t pid) {
    if (!ops || !ops->proc_exists) return false;
    return ops->proc_exists(pid);
}

int64_t pal_proc_run(const char *cmd, const char **argv) {
    if (!ops || !ops->proc_run) return -1;
    return ops->proc_run(cmd, argv);
}

// ── Extended Filesystem (UNSANBOXED) ────────────────

#if PAL_ALLOW_UNSANDBOXED

const char *pal_fs_ext(const char *path) {
    if (!ops || !ops->fs_ext) return "";
    return ops->fs_ext(path);
}

const char *pal_fs_dir(const char *path) {
    if (!ops || !ops->fs_dir) return ".";
    return ops->fs_dir(path);
}

const char *pal_fs_name(const char *path) {
    if (!ops || !ops->fs_name) return "";
    return ops->fs_name(path);
}

bool pal_fs_is_file(const char *path) {
    if (!pal_sbx_permit(path)) return false;
    if (!ops || !ops->fs_is_file) return false;
    return ops->fs_is_file(path);
}

bool pal_fs_copy(const char *src, const char *dst) {
    if (!pal_sbx_permit_or_error(src) || !pal_sbx_permit_or_error(dst)) return false;
    if (!ops || !ops->fs_copy) return false;
    return ops->fs_copy(src, dst);
}

bool pal_fs_move(const char *src, const char *dst) {
    if (!pal_sbx_permit_or_error(src) || !pal_sbx_permit_or_error(dst)) return false;
    if (!ops || !ops->fs_move) return false;
    return ops->fs_move(src, dst);
}

bool pal_fs_chmod(const char *path, const char *mode) {
    if (!pal_sbx_permit_or_error(path)) return false;
    if (!ops || !ops->fs_chmod) return false;
    return ops->fs_chmod(path, mode);
}

#endif // PAL_ALLOW_UNSANDBOXED

// ── Extended Environment ────────────────────────────

const char *pal_env_all(void) {
    if (!ops || !ops->env_all) return "";
    return ops->env_all();
}

// ── Extended I/O ────────────────────────────────────

void pal_io_print_err(const char *msg) {
    if (!ops || !ops->io_print_err) return;
    ops->io_print_err(msg);
}
