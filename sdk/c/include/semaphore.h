#pragma once
#include <pthread.h>
#include <limits.h>

#define SEM_VALUE_MAX INT_MAX
typedef struct { uint32_t value; } sem_t;

static inline int sem_init(sem_t *s, int shared, unsigned value) {
    if (shared || value > SEM_VALUE_MAX) {
        errno = shared ? ENOTSUP : EINVAL;
        return -1;
    }
    __atomic_store_n(&s->value, value, __ATOMIC_RELAXED);
    return 0;
}
static inline int sem_destroy(sem_t *s) { (void)s; return 0; }
static inline int sem_getvalue(sem_t *s, int *out) {
    *out = __atomic_load_n(&s->value, __ATOMIC_RELAXED);
    return 0;
}
static inline int sem_post(sem_t *s) {
    uint32_t v = __atomic_load_n(&s->value, __ATOMIC_RELAXED);
    do {
        if (v == SEM_VALUE_MAX) { errno = EOVERFLOW; return -1; }
    } while (!__atomic_compare_exchange_n(&s->value, &v, v+1, 0, __ATOMIC_RELEASE, __ATOMIC_RELAXED));
    yarix_wake_word(&s->value, 1);
    return 0;
}
static inline int yarix_sem_take(sem_t *s, int block, const struct timespec *limit) {
    for (;;) {
        uint32_t v = __atomic_load_n(&s->value, __ATOMIC_RELAXED);
        if (v) {
            if (__atomic_compare_exchange_n(&s->value, &v, v-1, 0, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED))
                return 0;
        } else if (!block) {
            errno = EAGAIN;
            return -1;
        } else if (limit) {
            int rc = yarix_timed_wait_word(&s->value, 0, CLOCK_REALTIME, limit->tv_sec, limit->tv_nsec);
            if (rc && rc != EAGAIN) { errno = rc; return -1; }
        } else {
            yarix_wait_word(&s->value, 0);
        }
    }
}
static inline int sem_trywait(sem_t *s) { return yarix_sem_take(s, 0, NULL); }
static inline int sem_wait(sem_t *s) { return yarix_sem_take(s, 1, NULL); }
static inline int sem_timedwait(sem_t *s, const struct timespec *limit) {
    return yarix_sem_take(s, 1, limit);
}
