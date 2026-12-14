#pragma once
#include <errno.h>
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#include <time.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef uintptr_t pthread_t;
typedef uint32_t pthread_key_t;
typedef struct { size_t stack; int detached; } pthread_attr_t;
typedef uint32_t pthread_mutex_t, pthread_cond_t, pthread_once_t;
typedef int pthread_mutexattr_t, pthread_condattr_t;
#define PTHREAD_MUTEX_INITIALIZER 0
#define PTHREAD_COND_INITIALIZER 0
#define PTHREAD_ONCE_INIT 0
#define PTHREAD_CREATE_JOINABLE 0
#define PTHREAD_CREATE_DETACHED 1
#define PTHREAD_STACK_MIN 16384
extern int yarix_pthread_create(pthread_t *, void *(*)(void *), uintptr_t, size_t, bool);
extern int yarix_pthread_join(pthread_t, uintptr_t *);
extern void yarix_wait_word(const uint32_t *, uint32_t);
extern void yarix_wake_word(const uint32_t *, uint32_t);
extern int yarix_timed_wait_word(const uint32_t *, uint32_t, int, long, long);
pthread_t pthread_self(void) __asm__("yarix_pthread_self");
int pthread_detach(pthread_t) __asm__("yarix_pthread_detach");
int pthread_key_create(pthread_key_t *, void (*)(void *)) __asm__("yarix_pthread_key_create");
int pthread_key_delete(pthread_key_t) __asm__("yarix_pthread_key_delete");
int pthread_setspecific(pthread_key_t, const void *) __asm__("yarix_pthread_setspecific");
void *pthread_getspecific(pthread_key_t) __asm__("yarix_pthread_getspecific");
static inline int pthread_equal(pthread_t a, pthread_t b) { return a == b; }
static inline int pthread_attr_init(pthread_attr_t *a) { a->stack=0; a->detached=0; return 0; }
static inline int pthread_attr_destroy(pthread_attr_t *a) { (void)a; return 0; }
static inline int pthread_attr_setstacksize(pthread_attr_t *a, size_t n) {
    if (n < PTHREAD_STACK_MIN || n > PTRDIFF_MAX) return EINVAL;
    a->stack=n;
    return 0;
}
static inline int pthread_attr_setdetachstate(pthread_attr_t *a, int state) {
    if (state != 0 && state != 1) return EINVAL;
    a->detached=state;
    return 0;
}
static inline int pthread_create(pthread_t *id, const pthread_attr_t *a, void *(*fn)(void *), void *arg) {
    if (!id || !fn) return EINVAL;
    return yarix_pthread_create(id, fn, (uintptr_t)arg, a ? a->stack : 0, a && a->detached);
}
static inline int pthread_join(pthread_t id, void **out) {
    uintptr_t value;
    int rc=yarix_pthread_join(id,&value);
    if (!rc && out) *out=(void *)value;
    return rc;
}
static inline int pthread_mutex_init(pthread_mutex_t *m, const pthread_mutexattr_t *a) {
    if (a) return ENOTSUP;
    *m=0;
    return 0;
}
static inline int pthread_mutex_destroy(pthread_mutex_t *m) {
    return __atomic_load_n(m,__ATOMIC_RELAXED) ? EBUSY : 0;
}
static inline int pthread_mutex_trylock(pthread_mutex_t *m) {
    uint32_t free_state=0;
    return __atomic_compare_exchange_n(m,&free_state,1,false,__ATOMIC_ACQUIRE,__ATOMIC_RELAXED) ? 0 : EBUSY;
}
static inline int pthread_mutex_lock(pthread_mutex_t *m) {
    if (!pthread_mutex_trylock(m)) return 0;
    // State 2 tells the unlocking thread to wake a waiter.
    while (__atomic_exchange_n(m,2,__ATOMIC_ACQUIRE)) yarix_wait_word(m,2);
    return 0;
}
static inline int pthread_mutex_unlock(pthread_mutex_t *m) {
    if (__atomic_exchange_n(m,0,__ATOMIC_RELEASE)==2) yarix_wake_word(m,1);
    return 0;
}
static inline int pthread_cond_init(pthread_cond_t *c, const pthread_condattr_t *a) {
    if (a) return ENOTSUP;
    *c=0;
    return 0;
}
static inline int pthread_cond_destroy(pthread_cond_t *c) { (void)c; return 0; }
static inline int pthread_cond_signal(pthread_cond_t *c) {
    __atomic_add_fetch(c,1,__ATOMIC_RELEASE);
    yarix_wake_word(c,1);
    return 0;
}
static inline int pthread_cond_broadcast(pthread_cond_t *c) {
    __atomic_add_fetch(c,1,__ATOMIC_RELEASE);
    yarix_wake_word(c,INT32_MAX);
    return 0;
}
static inline int pthread_cond_timedwait(pthread_cond_t *c,pthread_mutex_t *m,const struct timespec *t) {
    uint32_t seq=__atomic_load_n(c,__ATOMIC_ACQUIRE);
    pthread_mutex_unlock(m);
    int rc=0;
    if (t) rc=yarix_timed_wait_word(c,seq,CLOCK_REALTIME,t->tv_sec,t->tv_nsec);
    else yarix_wait_word(c,seq);
    pthread_mutex_lock(m);
    return rc;
}
static inline int pthread_cond_wait(pthread_cond_t *c,pthread_mutex_t *m) {
    return pthread_cond_timedwait(c,m,NULL);
}
static inline int pthread_once(pthread_once_t *once,void (*fn)(void)) {
    uint32_t zero=0;
    if (__atomic_compare_exchange_n(once,&zero,1,false,__ATOMIC_ACQUIRE,__ATOMIC_ACQUIRE)) {
        fn();
        __atomic_store_n(once,2,__ATOMIC_RELEASE);
        yarix_wake_word(once,INT32_MAX);
    } else {
        while (__atomic_load_n(once,__ATOMIC_ACQUIRE)!=2) yarix_wait_word(once,1);
    }
    return 0;
}
typedef struct { pthread_mutex_t lock; pthread_cond_t cond; unsigned count, waiting, generation; } pthread_barrier_t;
typedef int pthread_barrierattr_t;
#define PTHREAD_BARRIER_SERIAL_THREAD (-1)
static inline int pthread_barrier_init(pthread_barrier_t *b,const pthread_barrierattr_t *attr,unsigned count) {
    if (!count) return EINVAL;
    if (attr) return ENOTSUP;
    b->lock=b->cond=b->waiting=b->generation=0;
    b->count=count;
    return 0;
}
static inline int pthread_barrier_wait(pthread_barrier_t *b) {
    pthread_mutex_lock(&b->lock);
    unsigned generation=b->generation;
    int serial=(++b->waiting==b->count);
    if(serial) {
        b->waiting=0;
        ++b->generation;
        pthread_cond_broadcast(&b->cond);
    } else while(generation==b->generation) pthread_cond_wait(&b->cond,&b->lock);
    pthread_mutex_unlock(&b->lock);
    return serial ? PTHREAD_BARRIER_SERIAL_THREAD : 0;
}
static inline int pthread_barrier_destroy(pthread_barrier_t *b) {
    return b->waiting ? EBUSY : 0;
}
#ifdef __cplusplus
}
#endif
