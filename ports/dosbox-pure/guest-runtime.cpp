// Static ELF initialization and the Itanium local-static guard ABI.
#include <stdint.h>
#include <stddef.h>
extern "C" {
using Init = void (*)();
extern Init __init_array_start[], __init_array_end[];
int __real_main(int, char **);
void __real_exit(int);
void yarix_wake_word(const uint32_t *, uint32_t);
void yarix_wait_word(const uint32_t *, uint32_t);
void yarix_run_destructors();
void *__dso_handle = &__dso_handle;
int __wrap_main(int argc, char **argv) {
    for (Init *p = __init_array_start; p != __init_array_end; ++p) (*p)();
    int status = __real_main(argc, argv);
    yarix_run_destructors();
    return status;
}
void __wrap_exit(int status) { yarix_run_destructors(); __real_exit(status); }
void abort() { __real_exit(134); __builtin_unreachable(); }
// The first byte stays zero during initialization, as required by both targets.
int __cxa_guard_acquire(uint32_t *guard) {
    for (;;) {
        uint32_t expected = 0;
        if (__atomic_compare_exchange_n(guard, &expected, 256, false, __ATOMIC_ACQUIRE, __ATOMIC_ACQUIRE)) return 1;
        if (expected == 1) return 0;
        yarix_wait_word(guard, expected);
    }
}
void __cxa_guard_release(uint32_t *guard) {
    __atomic_store_n(guard, 1, __ATOMIC_RELEASE);
    yarix_wake_word(guard, UINT32_MAX);
}
void __cxa_guard_abort(uint32_t *guard) {
    __atomic_store_n(guard, 0, __ATOMIC_RELEASE);
    yarix_wake_word(guard, UINT32_MAX);
}
}
namespace std { struct nothrow_t {}; extern const nothrow_t nothrow = {}; }
