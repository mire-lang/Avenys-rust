/* A freestanding program that brings its own PAL symbol.
 *
 * The freestanding tier links neither the runtime nor the PAL, so a program
 * that calls a PAL function has to implement it. This file implements
 * `pal_cpu_count` and provides the entry point.
 */

extern int main(int argc, char **argv);

long pal_cpu_count(void) {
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
