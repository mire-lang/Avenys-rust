/* The entry point of a freestanding binary.
 *
 * A freestanding build links no C runtime and no C library, so the process
 * starts at `_start` and leaves through the exit syscall. `main` is the
 * entry point the compiler generates for the Mire program: it calls the
 * program's `main` and returns its status.
 *
 * The syscall numbers differ per architecture, so the exit is written once
 * per supported target.
 */

extern int main(int argc, char **argv);

#if defined(__x86_64__)
#define MIRE_EXIT(code)                                                          \
    __asm__ volatile("mov %0, %%edi\n\t"                                         \
                     "mov $60, %%eax\n\t"                                        \
                     "syscall"                                                   \
                     :                                                            \
                     : "r"(code)                                                 \
                     : "edi", "eax", "memory")
#elif defined(__aarch64__)
#define MIRE_EXIT(code)                                                          \
    __asm__ volatile("mov %0, x0\n\t"                                            \
                     "mov x8, #93\n\t"                                           \
                     "svc #0"                                                    \
                     :                                                            \
                     : "r"(code)                                                 \
                     : "x0", "x8", "memory")
#elif defined(__riscv)
#define MIRE_EXIT(code)                                                          \
    __asm__ volatile("mv a0, %0\n\t"                                             \
                     "li a7, 93\n\t"                                             \
                     "ecall"                                                     \
                     :                                                            \
                     : "r"(code)                                                 \
                     : "a0", "a7", "memory")
#else
#error "the freestanding fixture does not know this architecture"
#endif

void _start(void) {
    int code = main(0, 0);
    MIRE_EXIT(code);
    /* The syscall never returns. The loop keeps the function well formed for
     * compilers that do not provide `__builtin_unreachable` (tcc 0.9.27). */
    for (;;) {
    }
}
