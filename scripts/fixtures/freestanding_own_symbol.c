/* A freestanding program that brings its own symbol.
 *
 * The freestanding tier links neither the runtime nor the C library, so a
 * program that calls a symbol the compiler does not provide has to implement
 * it. This file implements `foreign_count` and provides the entry point.
 */

extern int main(int argc, char **argv);

long foreign_count(void) {
    return 4;
}

void _start(void) {
    int code = main(0, 0);
    __asm__ volatile("mov %0, %%edi\n\t"
                     "mov $60, %%eax\n\t"
                     "syscall"
                     :
                     : "r"(code)
                     : "edi", "eax", "memory");
    /* The syscall never returns. The loop keeps the function well formed for
     * compilers that do not provide `__builtin_unreachable` (tcc 0.9.27). */
    for (;;) {
    }
}
