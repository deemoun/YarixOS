#pragma once
#include <pthread.h>
#include <limits.h>

#define SEM_VALUE_MAX INT_MAX
typedef struct { uint32_t value; } sem_t;

#define SEM_FAILED ((sem_t *)0)
#ifdef __cplusplus
extern "C" {
#endif
bool yarix_cancel_semaphore(uintptr_t);
sem_t *sem_open(const char *, int, ...);
int sem_unlink(const char *);
int sem_close(sem_t *);
#ifdef __cplusplus
}
#endif
static inline int sem_init(sem_t *s, int shared, unsigned value) {
    // Shared mappings supply process-independent futex keys.
    (void)shared;
    if (value > SEM_VALUE_MAX) {
        errno = EINVAL;
        return -1;
    }
    __atomic_store_n(&s->value, value, __ATOMIC_RELAXED);
    return 0;
}
static inline int sem_destroy(sem_t *s) { (void)s; return 0; }
static inline int sem_getvalue(sem_t *s, int *out) {
    *out = __atomic_load_n(&s->value, __ATOMIC_RELAXED) & SEM_VALUE_MAX;
    return 0;
}
static inline int sem_post(sem_t *s) {
    uint32_t v = __atomic_load_n(&s->value, __ATOMIC_RELAXED);
    do {
        if ((v & SEM_VALUE_MAX) == SEM_VALUE_MAX) { errno = EOVERFLOW; return -1; }
    } while (!__atomic_compare_exchange_n(&s->value, &v, v+1, 0, __ATOMIC_RELEASE, __ATOMIC_RELAXED));
    yarix_wake_word(&s->value, 1);
    return 0;
}
static inline int yarix_sem_take(sem_t *s, int block, const struct timespec *limit) {
    for (;;) {
        if (block) pthread_testcancel();
        uint32_t v = __atomic_load_n(&s->value, __ATOMIC_RELAXED);
        if (v & SEM_VALUE_MAX) {
            if (__atomic_compare_exchange_n(&s->value, &v, v-1, 0, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED))
                return 0;
        } else if (!block) {
            errno = EAGAIN;
            return -1;
        } else {
            // The high bit is a cancellation generation, independent of count.
            int rc = 0;
            if (!yarix_cancel_semaphore((uintptr_t)&s->value)) {
                if (limit) rc = yarix_timed_wait_word(&s->value,v,CLOCK_REALTIME,limit->tv_sec,limit->tv_nsec);
                else yarix_wait_word(&s->value,v);
            }
            yarix_cancel_semaphore(0);
            pthread_testcancel();
            // A handler may have posted this exact semaphore while the
            // interrupted futex was returning. Consume that post first.
            if (rc==EINTR && (__atomic_load_n(&s->value,__ATOMIC_ACQUIRE)&SEM_VALUE_MAX)) continue;
            if (rc && rc != EAGAIN) { errno = rc; return -1; }
        }
    }
}
static inline int sem_trywait(sem_t *s) { return yarix_sem_take(s, 0, NULL); }
static inline int sem_wait(sem_t *s) { return yarix_sem_take(s, 1, NULL); }
static inline int sem_timedwait(sem_t *s, const struct timespec *limit) {
    return yarix_sem_take(s, 1, limit);
}
