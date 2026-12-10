// DOSBox's device workers and libretro frame handoff use guest futexes.
#pragma once
#include "../libretro-common/include/retro_timers.h"
#include <stddef.h>
#include <stdint.h>
extern "C" {
int yarix_spawn_detached(void *(*)(void *), void *, size_t);
void yarix_wait_word(const uint32_t *, uint32_t);
void yarix_wake_word(const uint32_t *, uint32_t);
}
#define THREAD_CC
struct Thread {
    using RET_t = void *;
    using FUNC_t = RET_t (*)(void *);
    static void StartDetached(FUNC_t entry, void *arg = nullptr) {
        if (yarix_spawn_detached(entry, arg, 2 * 1024 * 1024) < 0)
            __builtin_trap();
    }
};
class Mutex {
    uint32_t held = 0;
public:
    void Lock() {
        while (__atomic_exchange_n(&held, 1, __ATOMIC_ACQUIRE))
            yarix_wait_word(&held, 1);
    }
    void Unlock() {
        __atomic_store_n(&held, 0, __ATOMIC_RELEASE);
        yarix_wake_word(&held, 1);
    }
};
class Semaphore {
    uint32_t ready = 0;
public:
    void Post() {
        __atomic_store_n(&ready, 1, __ATOMIC_RELEASE);
        yarix_wake_word(&ready, 1);
    }
    void Wait() {
        while (!__atomic_exchange_n(&ready, 0, __ATOMIC_ACQUIRE))
            yarix_wait_word(&ready, 0);
    }
};
