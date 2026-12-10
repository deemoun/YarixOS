// Freestanding Linux entry point. Submit one path and propagate the opener's exit status.
#if defined(__aarch64__)
__asm__(".global _start\n_start: mov x0, sp\n b run");
static long call(long n,long a,long b,long c,long d) {
    register long nr __asm__("x8")=n, x0 __asm__("x0")=a, x1 __asm__("x1")=b,
                  x2 __asm__("x2")=c, x3 __asm__("x3")=d;
    __asm__ volatile("svc 0":"+r"(x0):"r"(nr),"r"(x1),"r"(x2),"r"(x3):"memory");
    return x0;
}
enum {WAIT=260, EXIT=93, WRITE=64};
#else
__asm__(".global _start\n_start: mov %rsp,%rdi\n call run");
static long call(long n,long a,long b,long c,long d) {
    register long fourth __asm__("r10")=d;
    __asm__ volatile("syscall":"+a"(n):"D"(a),"S"(b),"d"(c),"r"(fourth):"rcx","r11","memory");
    return n;
}
enum {WAIT=61, EXIT=60, WRITE=1};
#endif

static int equal(const char *a, const char *b) {
    while (*a && *a == *b) { ++a; ++b; }
    return *a == *b;
}

void run(long *stack) {
    long count = *stack;
    char **args = (char **)(stack + 1);
    int explain = count > 1 && equal(args[1], "--explain");
    int option = explain || (count > 1 && equal(args[1], "--"));
    int code = 2;
    if (count == 2 + option) {
        long child = call(0x59580002, (long)args[1 + option], explain, 0, 0);
        int status = 0;
        long done;
        do { done = child < 0 ? child : call(WAIT, child, (long)&status, 0, 0); } while (child >= 0 && done == -4);
        code = done < 0 || (status & 127) ? 1 : (status >> 8) & 255;
    } else {
        const char msg[] = "usage: open [--explain | --] PATH\n";
        call(WRITE, 2, (long)msg, sizeof(msg)-1, 0);
    }
    call(EXIT, code, 0, 0, 0);
    __builtin_unreachable();
}
