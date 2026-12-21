// thread.c — the thread the runtime starts for a closure.
//
// A thread is the machine's, not the platform layer's: the platform layer
// is written in Mire and the language has its own spelling for starting
// one. What the runtime offers is the closure, the pair of a function and
// the environment it closes over, handed to the machine as a thread.

#include "runtime.h"

#if defined(__wasm__)

// A WebAssembly program in the WASI preview 1 profile has the one thread it
// was given and no other: there is no thread to start and none to join.
int64_t rt_thread_spawn_closure(void *fn_ptr, void *env_ptr) {
    (void)fn_ptr;
    (void)env_ptr;
    return -1;
}

int64_t rt_thread_join(int64_t tid, void *ret_storage) {
    (void)tid;
    (void)ret_storage;
    return -1;
}

#else

#include <pthread.h>

static void *closure_thread_start(void *arg) {
    void **closure = (void **)arg;
    int64_t (*fn)(void *) = (int64_t (*)(void *))closure[0];
    void *env = closure[1];
    free(arg);
    int64_t result = fn(env);
    return (void *)result;
}

// The allocator stops taking its lock once a program can have more than one
// thread. Marking it before pthread_create keeps the allocation that hands
// the closure to the new thread safe as well.
int64_t rt_thread_spawn_closure(void *fn_ptr, void *env_ptr) {
    void **closure = (void **)rt_malloc((int64_t)(sizeof(void *) * 2));
    if (!closure) return -1;
    closure[0] = fn_ptr;
    closure[1] = env_ptr;
    pthread_t tid;
    rt_runtime_mark_threaded();
    if (pthread_create(&tid, NULL, closure_thread_start, closure) != 0) {
        free(closure);
        return -1;
    }
    return (int64_t)tid;
}

// Wait for a thread to end. The value the thread returned is written to
// `ret_storage` when there is somewhere to write it; the answer is 0 when
// the thread was joined and -1 when it could not be.
int64_t rt_thread_join(int64_t tid, void *ret_storage) {
    void *retval = NULL;
    if (pthread_join((pthread_t)tid, &retval) != 0) return -1;
    if (ret_storage) { *(void **)ret_storage = retval; }
    return 0;
}

#endif
