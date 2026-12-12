#if defined(__aarch64__)
__asm__(".global _start\n_start: mov x0, sp\n b run");
static long call(long n,long a,long b,long c,long d) {
    register long nr __asm__("x8")=n, x0 __asm__("x0")=a, x1 __asm__("x1")=b,
                  x2 __asm__("x2")=c, x3 __asm__("x3")=d;
    __asm__ volatile("svc 0":"+r"(x0):"r"(nr),"r"(x1),"r"(x2),"r"(x3):"memory");
    return x0;
}
enum {EXEC=221, EXIT=93, WRITE=64};
#else
__asm__(".global _start\n_start: mov %rsp,%rdi\n call run");
static long call(long n,long a,long b,long c,long d) {
    register long fourth __asm__("r10")=d;
    __asm__ volatile("syscall":"+a"(n):"D"(a),"S"(b),"d"(c),"r"(fourth):"rcx","r11","memory");
    return n;
}
enum {EXEC=59, EXIT=60, WRITE=1};
#endif

// Filled by appctl when the bundle is staged. These fields live in the ELF
// data segment so no shell parsing occurs and each app uses its private libs.
static volatile char target[512] = "YARIX_APP_EXECUTABLE_V1";
static volatile char library_path[512] = "YARIX_APP_LIBRARY_PATH_V1";

void run(long *stack) {
    char **argv = (char **)(stack + 1);
    char **env = argv + stack[0] + 1;
    char *child_env[256];
    unsigned count = 0;
    child_env[count++] = (char *)library_path;
    for (; *env; ++env) {
        const char *prefix = "LD_LIBRARY_PATH=";
        const char *p = *env;
        while (*prefix && *p == *prefix) { ++p; ++prefix; }
        if (!*prefix) continue;
        if (count == 255) { call(EXIT, 126, 0, 0, 0); __builtin_unreachable(); }
        child_env[count++] = *env;
    }
    child_env[count] = 0;
    call(EXEC, (long)target, (long)argv, (long)child_env, 0);
    const char msg[] = "Cannot execute installed Linux program\n";
    call(WRITE, 2, (long)msg, sizeof(msg)-1, 0);
    call(EXIT, 126, 0, 0, 0);
    __builtin_unreachable();
}
