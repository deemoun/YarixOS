#include <stdint.h>
#include <stdlib.h>

typedef void (*Initializer)(void);
extern Initializer __init_array_start[], __init_array_end[];
extern int __real_main(int, char **);
extern void __real_exit(int);
extern void yarix_finish_main_tls(void);
extern void yarix_run_destructors(void);
extern uintptr_t yarix_stack_guard(void);

void *__dso_handle = &__dso_handle;
uintptr_t __stack_chk_guard;

void __stack_chk_fail(void) { abort(); }

int __wrap_main(int argc, char **argv) {
    __stack_chk_guard = yarix_stack_guard();
#ifdef YARIX_CXX_SDK
    extern int yarix_bind_imports(void) __attribute__((weak));
    if (yarix_bind_imports && yarix_bind_imports()) return 126;
#endif
    for (Initializer *init = __init_array_start; init != __init_array_end; ++init) (*init)();
    int result = __real_main(argc, argv);
    yarix_finish_main_tls();
    yarix_run_destructors();
    return result;
}
void __wrap_exit(int code) {
    yarix_finish_main_tls();
    yarix_run_destructors();
    __real_exit(code);
}

#include <stdio.h>
void __assert_fail(const char *condition, const char *file, int line, const char *function) {
    fprintf(stderr, "%s:%d: %s: assertion %s failed\n", file, line, function, condition);
    abort();
}
