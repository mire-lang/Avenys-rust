// atomic.c — the atomic cell.
//
// A cell is a lock and a payload. The lock is what makes a read of the cell
// and a write of it indivisible: the thread that reads holds the lock while
// it reads, and the thread that writes holds the lock while it writes, so
// the two cannot overlap.
//
// The cell is a handle: the program holds the address of the cell and the
// payload lives behind it. The address never changes, so a cell can be
// handed to a thread without copying the payload.
//
// The cell is shared, so it counts its holders. A program may hold the same
// cell in more than one place — the thread and the function that started it,
// for one — and the cell frees itself when the last holder lets go of it.
//
// The lock is a mutex of the C library, and the C library's mutex is a
// pthread mutex. A WebAssembly program in the WASI preview 1 profile has the
// one thread it was given and no other, so a cell there needs no lock at
// all: there is nobody to race with.

#include "runtime.h"

#if defined(__wasm__)

typedef struct {
    int64_t refs;
    union {
        int64_t i64;
        double f64;
    } value;
} rt_atomic_cell;

#else

#include <pthread.h>

typedef struct {
    pthread_mutex_t lock;
    int64_t refs;
    union {
        int64_t i64;
        double f64;
    } value;
} rt_atomic_cell;

#endif

// The cell of a value, or null when there is no memory for it.
static rt_atomic_cell *atomic_alloc(void) {
    rt_atomic_cell *cell = (rt_atomic_cell *)rt_malloc((int64_t)sizeof(rt_atomic_cell));
    if (!cell) return NULL;
#if !defined(__wasm__)
    if (pthread_mutex_init(&cell->lock, NULL) != 0) {
        free(cell);
        return NULL;
    }
#endif
    cell->refs = 1;
    cell->value.i64 = 0;
    return cell;
}

// The cell behind a handle, or null when the handle is not one.
static rt_atomic_cell *atomic_of(void *handle) {
    return (rt_atomic_cell *)handle;
}

void *rt_atomic_new_i64(int64_t value) {
    rt_atomic_cell *cell = atomic_alloc();
    if (!cell) return NULL;
    cell->value.i64 = value;
    return cell;
}

void *rt_atomic_new_f64(double value) {
    rt_atomic_cell *cell = atomic_alloc();
    if (!cell) return NULL;
    cell->value.f64 = value;
    return cell;
}

int64_t rt_atomic_load_i64(void *handle) {
    rt_atomic_cell *cell = atomic_of(handle);
    if (!cell) return 0;
#if !defined(__wasm__)
    pthread_mutex_lock(&cell->lock);
    int64_t value = cell->value.i64;
    pthread_mutex_unlock(&cell->lock);
    return value;
#else
    return cell->value.i64;
#endif
}

double rt_atomic_load_f64(void *handle) {
    rt_atomic_cell *cell = atomic_of(handle);
    if (!cell) return 0.0;
#if !defined(__wasm__)
    pthread_mutex_lock(&cell->lock);
    double value = cell->value.f64;
    pthread_mutex_unlock(&cell->lock);
    return value;
#else
    return cell->value.f64;
#endif
}

void rt_atomic_store_i64(void *handle, int64_t value) {
    rt_atomic_cell *cell = atomic_of(handle);
    if (!cell) return;
#if !defined(__wasm__)
    pthread_mutex_lock(&cell->lock);
    cell->value.i64 = value;
    pthread_mutex_unlock(&cell->lock);
#else
    cell->value.i64 = value;
#endif
}

void rt_atomic_store_f64(void *handle, double value) {
    rt_atomic_cell *cell = atomic_of(handle);
    if (!cell) return;
#if !defined(__wasm__)
    pthread_mutex_lock(&cell->lock);
    cell->value.f64 = value;
    pthread_mutex_unlock(&cell->lock);
#else
    cell->value.f64 = value;
#endif
}

// One more holder of the cell. The count lives under the lock, so two
// threads that keep the cell at the same time cannot lose a count between
// them.
void rt_atomic_retain(void *handle) {
    rt_atomic_cell *cell = atomic_of(handle);
    if (!cell) return;
#if !defined(__wasm__)
    pthread_mutex_lock(&cell->lock);
#endif
    cell->refs += 1;
#if !defined(__wasm__)
    pthread_mutex_unlock(&cell->lock);
#endif
}

// One holder less. The cell goes away when the last holder lets go of it.
void rt_atomic_release(void *handle) {
    rt_atomic_cell *cell = atomic_of(handle);
    if (!cell) return;
#if !defined(__wasm__)
    pthread_mutex_lock(&cell->lock);
#endif
    cell->refs -= 1;
    int64_t refs = cell->refs;
#if !defined(__wasm__)
    pthread_mutex_unlock(&cell->lock);
    if (refs > 0) return;
    pthread_mutex_destroy(&cell->lock);
#else
    if (refs > 0) return;
#endif
    free(cell);
}
