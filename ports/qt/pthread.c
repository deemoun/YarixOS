/* Guest worker lifecycle using the pinned musl 1.2.5 attribute layout. */
#include <pthread.h>
#include <stdint.h>
#include <stdbool.h>
#include <errno.h>
#include <string.h>

extern int yarix_pthread_create(uintptr_t *, void *(*)(void *), uintptr_t, size_t, bool);
extern int yarix_pthread_join(uintptr_t, uintptr_t *);
extern int yarix_pthread_detach(uintptr_t);
extern uintptr_t yarix_pthread_self(void);

pthread_t pthread_self(void) { return (pthread_t)yarix_pthread_self(); }

int pthread_create(pthread_t *out, const pthread_attr_t *attr,
                   void *(*entry)(void *), void *arg) {
    enum { detach_index = 3 * sizeof(unsigned long) / sizeof(int) };
    if (attr && (attr->__u.__s[2] || attr->__u.__i[detach_index + 1]))
        return ENOTSUP;
    uintptr_t id;
    int rc = yarix_pthread_create(&id, entry, (uintptr_t)arg,
                                  attr ? attr->__u.__s[0] : 0,
                                  attr && attr->__u.__i[detach_index] == PTHREAD_CREATE_DETACHED);
    if (!rc) *out = (pthread_t)id;
    return rc;
}

int pthread_join(pthread_t id, void **value) {
    uintptr_t result;
    int rc = yarix_pthread_join((uintptr_t)id, &result);
    if (value && !rc) *value = (void *)result;
    return rc;
}
int pthread_detach(pthread_t id) { return yarix_pthread_detach((uintptr_t)id); }

int pthread_attr_init(pthread_attr_t *attr) {
    *attr = (pthread_attr_t){0};
    attr->__u.__s[0] = 256 * 1024;
    return 0;
}
int pthread_attr_destroy(pthread_attr_t *attr) { (void)attr; return 0; }
int pthread_attr_setstacksize(pthread_attr_t *attr, size_t size) {
    if (size < 16384 || size > PTRDIFF_MAX) return EINVAL;
    attr->__u.__s[0] = size;
    return 0;
}
int pthread_attr_setdetachstate(pthread_attr_t *attr, int state) {
    if (state != PTHREAD_CREATE_JOINABLE && state != PTHREAD_CREATE_DETACHED) return EINVAL;
    attr->__u.__i[3 * sizeof(unsigned long) / sizeof(int)] = state;
    return 0;
}

extern int yarix_pthread_key_create(unsigned *, void (*)(void *));
extern int yarix_pthread_key_delete(unsigned);
extern int yarix_pthread_setspecific(unsigned, uintptr_t);
extern uintptr_t yarix_pthread_getspecific(unsigned);

int pthread_key_create(pthread_key_t *key, void (*destroy)(void *)) {
    return yarix_pthread_key_create(key, destroy);
}
int pthread_key_delete(pthread_key_t key) { return yarix_pthread_key_delete(key); }
int pthread_setspecific(pthread_key_t key, const void *value) {
    return yarix_pthread_setspecific(key, (uintptr_t)value);
}
void *pthread_getspecific(pthread_key_t key) {
    return (void *)yarix_pthread_getspecific(key);
}

extern void yarix_wait_word(const uint32_t *, uint32_t);
extern void yarix_wake_word(const uint32_t *, uint32_t);

int pthread_mutexattr_init(pthread_mutexattr_t *attr) { attr->__attr = 0; return 0; }
int pthread_mutexattr_destroy(pthread_mutexattr_t *attr) { (void)attr; return 0; }
int pthread_mutexattr_settype(pthread_mutexattr_t *attr, int type) {
    if (type != PTHREAD_MUTEX_NORMAL && type != PTHREAD_MUTEX_RECURSIVE) return ENOTSUP;
    attr->__attr = type;
    return 0;
}
int pthread_mutex_init(pthread_mutex_t *m, const pthread_mutexattr_t *attr) {
    if (attr && attr->__attr && attr->__attr != PTHREAD_MUTEX_RECURSIVE) return ENOTSUP;
    *m = (pthread_mutex_t)PTHREAD_MUTEX_INITIALIZER;
    m->__u.__i[0] = attr ? attr->__attr : PTHREAD_MUTEX_NORMAL;
    return 0;
}
int pthread_mutex_destroy(pthread_mutex_t *m) {
    return __atomic_load_n(&m->__u.__i[1], __ATOMIC_RELAXED) ? EBUSY : 0;
}
int pthread_mutex_trylock(pthread_mutex_t *m) {
    bool recursive = m->__u.__i[0] == PTHREAD_MUTEX_RECURSIVE;
    void *self = recursive ? (void *)pthread_self() : NULL;
    if (recursive && __atomic_load_n(&m->__u.__p[2], __ATOMIC_RELAXED) == self) {
        if (m->__u.__i[2] == INT32_MAX) return EAGAIN;
        m->__u.__i[2]++;
        return 0;
    }
    int expected = 0;
    if (!__atomic_compare_exchange_n(&m->__u.__i[1], &expected, 1, false,
                                       __ATOMIC_ACQUIRE, __ATOMIC_RELAXED)) return EBUSY;
    if (recursive) __atomic_store_n(&m->__u.__p[2], self, __ATOMIC_RELAXED);
    return 0;
}
int pthread_mutex_lock(pthread_mutex_t *m) {
    int rc;
    while ((rc = pthread_mutex_trylock(m)) == EBUSY)
        yarix_wait_word((const uint32_t *)&m->__u.__i[1], 1);
    return rc;
}
int pthread_mutex_unlock(pthread_mutex_t *m) {
    if (m->__u.__i[0] == PTHREAD_MUTEX_RECURSIVE) {
        if (__atomic_load_n(&m->__u.__p[2], __ATOMIC_RELAXED) != (void *)pthread_self()) return EPERM;
        if (m->__u.__i[2]) { m->__u.__i[2]--; return 0; }
        __atomic_store_n(&m->__u.__p[2], NULL, __ATOMIC_RELAXED);
    }
    __atomic_store_n(&m->__u.__i[1], 0, __ATOMIC_RELEASE);
    yarix_wake_word((const uint32_t *)&m->__u.__i[1], 1);
    return 0;
}

/* Nonnegative values count readers. A writer owns the word at -1. */
static int rwlock_acquire(pthread_rwlock_t *rw, bool writer) {
    volatile int *state = &rw->__u.__i[0];
    for (;;) {
        int value = __atomic_load_n(state, __ATOMIC_RELAXED);
        if (value < 0 || (writer && value)) {
            yarix_wait_word((const uint32_t *)state, (uint32_t)value);
            continue;
        }
        if (value == INT32_MAX) return EAGAIN;
        if (__atomic_compare_exchange_n(state, &value, writer ? -1 : value + 1,
                                        false, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED))
            return 0;
    }
}
int pthread_rwlock_rdlock(pthread_rwlock_t *rw) { return rwlock_acquire(rw, false); }
int pthread_rwlock_wrlock(pthread_rwlock_t *rw) { return rwlock_acquire(rw, true); }
int pthread_rwlock_unlock(pthread_rwlock_t *rw) {
    volatile int *state = &rw->__u.__i[0];
    if (__atomic_load_n(state, __ATOMIC_RELAXED) < 0)
        __atomic_store_n(state, 0, __ATOMIC_RELEASE);
    else if (__atomic_sub_fetch(state, 1, __ATOMIC_RELEASE) != 0)
        return 0;
    yarix_wake_word((const uint32_t *)state, UINT32_MAX);
    return 0;
}

int pthread_once(pthread_once_t *once, void (*initialize)(void)) {
    int state = 0;
    if (__atomic_compare_exchange_n(once, &state, 1, false, __ATOMIC_ACQUIRE, __ATOMIC_ACQUIRE)) {
        initialize();
        __atomic_store_n(once, 2, __ATOMIC_RELEASE);
        yarix_wake_word((const uint32_t *)once, UINT32_MAX);
    } else {
        while (__atomic_load_n(once, __ATOMIC_ACQUIRE) != 2)
            yarix_wait_word((const uint32_t *)once, 1);
    }
    return 0;
}

#include <semaphore.h>
#include <limits.h>
extern int yarix_timed_wait_word(const uint32_t *, uint32_t, int, int64_t, int64_t);
static int wait_until(const uint32_t *word, uint32_t expected, int clock, const struct timespec *end) {
    if (end) return yarix_timed_wait_word(word, expected, clock, end->tv_sec, end->tv_nsec);
    yarix_wait_word(word, expected);
    return 0;
}

int pthread_condattr_init(pthread_condattr_t *attr) { attr->__attr = CLOCK_REALTIME; return 0; }
int pthread_condattr_destroy(pthread_condattr_t *attr) { (void)attr; return 0; }
int pthread_condattr_setclock(pthread_condattr_t *attr, clockid_t clock) {
    if (clock != CLOCK_MONOTONIC && clock != CLOCK_REALTIME) return EINVAL;
    attr->__attr = clock;
    return 0;
}
int pthread_cond_init(pthread_cond_t *cv, const pthread_condattr_t *attr) {
    *cv = (pthread_cond_t)PTHREAD_COND_INITIALIZER;
    cv->__u.__i[1] = attr ? attr->__attr : CLOCK_REALTIME;
    return 0;
}
int pthread_cond_destroy(pthread_cond_t *cv) { (void)cv; return 0; }
int pthread_cond_timedwait(pthread_cond_t *cv, pthread_mutex_t *m, const struct timespec *end) {
    uint32_t *sequence = (uint32_t *)&cv->__u.__i[0];
    uint32_t expected = __atomic_load_n(sequence, __ATOMIC_ACQUIRE);
    pthread_mutex_unlock(m);
    int result = wait_until(sequence, expected, cv->__u.__i[1], end);
    pthread_mutex_lock(m);
    return result;
}
int pthread_cond_wait(pthread_cond_t *cv, pthread_mutex_t *m) { return pthread_cond_timedwait(cv, m, NULL); }
static int notify(pthread_cond_t *cv, uint32_t count) {
    uint32_t *sequence = (uint32_t *)&cv->__u.__i[0];
    __atomic_add_fetch(sequence, 1, __ATOMIC_RELEASE);
    yarix_wake_word(sequence, count);
    return 0;
}
int pthread_cond_signal(pthread_cond_t *cv) { return notify(cv, 1); }
int pthread_cond_broadcast(pthread_cond_t *cv) { return notify(cv, UINT32_MAX); }

static int sem_error(int number) { errno = number; return -1; }
int sem_init(sem_t *sem, int shared, unsigned value) {
    if (shared) return sem_error(ENOTSUP);
    if (value > INT_MAX) return sem_error(EINVAL);
    sem->__val[0] = value;
    return 0;
}
int sem_destroy(sem_t *sem) { (void)sem; return 0; }
int sem_timedwait(sem_t *sem, const struct timespec *end) {
    volatile int *word = &sem->__val[0];
    for (;;) {
        int value = __atomic_load_n(word, __ATOMIC_RELAXED);
        if (value > 0) {
            if (__atomic_compare_exchange_n(word, &value, value - 1, false, __ATOMIC_ACQUIRE, __ATOMIC_RELAXED))
                return 0;
        } else {
            int error = wait_until((const uint32_t *)word, 0, CLOCK_REALTIME, end);
            if (error) return sem_error(error);
        }
    }
}
int sem_wait(sem_t *sem) { return sem_timedwait(sem, NULL); }
int sem_post(sem_t *sem) {
    volatile int *word = &sem->__val[0];
    int value = __atomic_load_n(word, __ATOMIC_RELAXED);
    do {
        if (value == INT_MAX) return sem_error(EOVERFLOW);
    } while (!__atomic_compare_exchange_n(word, &value, value + 1, false, __ATOMIC_RELEASE, __ATOMIC_RELAXED));
    yarix_wake_word((const uint32_t *)word, 1);
    return 0;
}
