#pragma once
#include <errno.h>
#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
#include <time.h>
#include <sched.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef uintptr_t pthread_t;
typedef uint32_t pthread_key_t;
typedef struct { size_t stack; int detached, explicit_sched, policy, priority; } pthread_attr_t;
#include <unistd.h>
typedef struct { uint32_t state; uint16_t type, depth; uint64_t owner; } pthread_mutex_t;
typedef uint32_t pthread_cond_t, pthread_once_t;
#define PTHREAD_MUTEX_NORMAL 0
#define PTHREAD_MUTEX_DEFAULT PTHREAD_MUTEX_NORMAL
#define PTHREAD_MUTEX_RECURSIVE 1
#define PTHREAD_MUTEX_ERRORCHECK 2
#define PTHREAD_PROCESS_PRIVATE 0
#define PTHREAD_PROCESS_SHARED 1
typedef int pthread_mutexattr_t, pthread_condattr_t;
#define PTHREAD_MUTEX_INITIALIZER {0,0,0,0}
#define PTHREAD_COND_INITIALIZER 0
#define PTHREAD_ONCE_INIT 0
#define PTHREAD_CREATE_JOINABLE 0
#define PTHREAD_CREATE_DETACHED 1
#define PTHREAD_STACK_MIN 16384
#define PTHREAD_CANCELED ((void *)-1)
#define PTHREAD_CANCEL_ENABLE 0
#define PTHREAD_CANCEL_DISABLE 1
#define PTHREAD_CANCEL_DEFERRED 0
#define PTHREAD_CANCEL_ASYNCHRONOUS 1
int pthread_kill(pthread_t, int);
int pthread_cancel(pthread_t) __asm__("yarix_pthread_cancel");
int pthread_setcancelstate(int,int *) __asm__("yarix_pthread_setcancelstate");
void pthread_testcancel(void) __asm__("yarix_pthread_testcancel");
int pthread_setcanceltype(int,int *) __asm__("yarix_pthread_setcanceltype");
void yarix_cleanup_push(void (*)(void *), void *);
void yarix_cleanup_pop(int);
#define pthread_cleanup_push(fn,arg) do { yarix_cleanup_push((fn),(arg));
#define pthread_cleanup_pop(run) yarix_cleanup_pop(run); } while (0)
void pthread_exit(void *) __asm__("yarix_pthread_exit") __attribute__((noreturn));
int pthread_atfork(void (*)(void), void (*)(void), void (*)(void));
extern int yarix_pthread_create(pthread_t *, void *(*)(void *), uintptr_t, size_t, bool);
extern int yarix_create_scheduled(pthread_t *, void *(*)(void *), uintptr_t, size_t, bool, uint64_t);
extern int yarix_thread_policy(pthread_t, bool, uint64_t *);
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
static inline int pthread_attr_init(pthread_attr_t *a) { a->stack=0; a->detached=a->explicit_sched=a->policy=a->priority=0; return 0; }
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
    if (a && a->explicit_sched) {
        uint64_t mode=((uint64_t)a->priority<<8) | a->policy;
        return yarix_create_scheduled(id,fn,(uintptr_t)arg,a->stack,a->detached,mode);
    }
    return yarix_pthread_create(id, fn, (uintptr_t)arg, a ? a->stack : 0, a && a->detached);
}
static inline int pthread_join(pthread_t id, void **out) {
    uintptr_t value;
    int rc=yarix_pthread_join(id,&value);
    if (!rc && out) *out=(void *)value;
    return rc;
}
static inline int pthread_mutexattr_init(pthread_mutexattr_t *a) { *a=0; return 0; }
static inline int pthread_mutexattr_destroy(pthread_mutexattr_t *a) { (void)a; return 0; }
static inline int pthread_mutexattr_settype(pthread_mutexattr_t *a,int kind) {
    if (kind<0 || kind>2) return EINVAL;
    *a=(*a & ~3)|kind;
    return 0;
}
static inline int pthread_mutexattr_gettype(const pthread_mutexattr_t *a,int *kind) {
    *kind=*a & 3; return 0;
}
static inline int pthread_mutexattr_setpshared(pthread_mutexattr_t *a,int shared) {
    if (shared!=0 && shared!=1) return EINVAL;
    *a=(*a & ~4)|(shared<<2);
    return 0;
}
static inline int pthread_mutexattr_getpshared(const pthread_mutexattr_t *a,int *shared) {
    *shared=(*a>>2)&1; return 0;
}
static inline int pthread_mutex_init(pthread_mutex_t *m, const pthread_mutexattr_t *a) {
    if (a && (*a & ~7 || (*a & 3)==3)) return EINVAL;
    m->state=0; m->depth=0; m->owner=0; m->type=a ? *a & 3 : 0;
    return 0;
}
static inline int pthread_mutex_destroy(pthread_mutex_t *m) {
    return __atomic_load_n(&m->state,__ATOMIC_RELAXED) ? EBUSY : 0;
}
static inline uint64_t yarix_lock_owner(void) {
    // Workers have odd IDs. The main thread has an aligned TLS address.
    uintptr_t tid=pthread_self();
    return ((uint64_t)(uint32_t)getpid()<<32) | ((tid&1) ? (uint32_t)tid : 0);
}
static inline int yarix_mutex_take(pthread_mutex_t *m,int attempt,const struct timespec *limit) {
    uint64_t me=m->type ? yarix_lock_owner() : 0;
    uint32_t free_state=0;
    if (!__atomic_compare_exchange_n(&m->state,&free_state,1,false,__ATOMIC_ACQUIRE,__ATOMIC_RELAXED)) {
        if (m->type && __atomic_load_n(&m->owner,__ATOMIC_RELAXED)==me) {
            if (m->type==PTHREAD_MUTEX_ERRORCHECK) return attempt ? EBUSY : EDEADLK;
            if (m->depth==65535) return EAGAIN;
            ++m->depth;
            return 0;
        }
        if (attempt) return EBUSY;
        while (__atomic_exchange_n(&m->state,2,__ATOMIC_ACQUIRE)) {
            if (limit) {
                int rc=yarix_timed_wait_word(&m->state,2,CLOCK_REALTIME,limit->tv_sec,limit->tv_nsec);
                if (rc && rc!=EINTR) return rc;
            } else yarix_wait_word(&m->state,2);
        }
    }
    if (m->type) {
        m->depth=1;
        __atomic_store_n(&m->owner,me,__ATOMIC_RELAXED);
    }
    return 0;
}
static inline int pthread_mutex_trylock(pthread_mutex_t *m) { return yarix_mutex_take(m,1,NULL); }
static inline int pthread_mutex_lock(pthread_mutex_t *m) { return yarix_mutex_take(m,0,NULL); }
static inline int pthread_mutex_timedlock(pthread_mutex_t *m,const struct timespec *t) {
    return yarix_mutex_take(m,0,t);
}
static inline int pthread_mutex_unlock(pthread_mutex_t *m) {
    if (m->type) {
        if (__atomic_load_n(&m->owner,__ATOMIC_RELAXED)!=yarix_lock_owner()) return EPERM;
        if (--m->depth) return 0;
        __atomic_store_n(&m->owner,0,__ATOMIC_RELAXED);
    }
    if (__atomic_exchange_n(&m->state,0,__ATOMIC_RELEASE)==2) yarix_wake_word(&m->state,1);
    return 0;
}
static inline int pthread_condattr_init(pthread_condattr_t *a) { *a=0; return 0; }
static inline int pthread_condattr_destroy(pthread_condattr_t *a) { (void)a; return 0; }
static inline int pthread_condattr_setpshared(pthread_condattr_t *a,int v) {
    return pthread_mutexattr_setpshared(a,v);
}
static inline int pthread_condattr_getpshared(const pthread_condattr_t *a,int *v) {
    return pthread_mutexattr_getpshared(a,v);
}
static inline int pthread_condattr_setclock(pthread_condattr_t *a,clockid_t clock) {
    if (clock!=CLOCK_REALTIME && clock!=CLOCK_MONOTONIC) return EINVAL;
    *a=(*a & ~1) | clock;
    return 0;
}
static inline int pthread_condattr_getclock(const pthread_condattr_t *a,clockid_t *clock) {
    *clock=*a & 1;
    return 0;
}
static inline int pthread_cond_init(pthread_cond_t *c, const pthread_condattr_t *a) {
    if (a && (*a & ~5)) return EINVAL;
    *c=a ? (*a & 1) : 0;
    return 0;
}
static inline int pthread_cond_destroy(pthread_cond_t *c) { (void)c; return 0; }
static inline int pthread_cond_signal(pthread_cond_t *c) {
    __atomic_add_fetch(c,2,__ATOMIC_RELEASE);
    yarix_wake_word(c,1);
    return 0;
}
static inline int pthread_cond_broadcast(pthread_cond_t *c) {
    __atomic_add_fetch(c,2,__ATOMIC_RELEASE);
    yarix_wake_word(c,INT32_MAX);
    return 0;
}
extern bool yarix_cancel_condition(uintptr_t);
static inline int pthread_cond_timedwait(pthread_cond_t *c,pthread_mutex_t *m,const struct timespec *t) {
    uint32_t seq=__atomic_load_n(c,__ATOMIC_ACQUIRE);
    if (yarix_cancel_condition((uintptr_t)c)) {
        yarix_cancel_condition(0);
        pthread_testcancel();
    }
    pthread_mutex_unlock(m);
    int rc=0;
    if (t) rc=yarix_timed_wait_word(c,seq,seq & 1,t->tv_sec,t->tv_nsec);
    else yarix_wait_word(c,seq);
    yarix_cancel_condition(0);
    pthread_mutex_lock(m);
    pthread_testcancel();
    return rc;
}
static inline int pthread_cond_wait(pthread_cond_t *c,pthread_mutex_t *m) {
    return pthread_cond_timedwait(c,m,NULL);
}
static inline void yarix_once_reset(void *arg) {
    pthread_once_t *once = (pthread_once_t *)arg;
    __atomic_store_n(once,0,__ATOMIC_RELEASE);
    yarix_wake_word(once,INT32_MAX);
}
static inline int pthread_once(pthread_once_t *once,void (*fn)(void)) {
    for (;;) {
        uint32_t state=__atomic_load_n(once,__ATOMIC_ACQUIRE);
        if (state==2) return 0;
        if (state==1) {
            yarix_wait_word(once,1);
            continue;
        }
        if (!__atomic_compare_exchange_n(once,&state,1,false,__ATOMIC_ACQUIRE,__ATOMIC_RELAXED))
            continue;
        pthread_cleanup_push(yarix_once_reset,once);
        fn();
        pthread_cleanup_pop(0);
        __atomic_store_n(once,2,__ATOMIC_RELEASE);
        yarix_wake_word(once,INT32_MAX);
        return 0;
    }
}
typedef struct { pthread_mutex_t lock; pthread_cond_t cond; unsigned count, waiting, generation; } pthread_barrier_t;
typedef int pthread_barrierattr_t;
#define PTHREAD_BARRIER_SERIAL_THREAD (-1)
static inline int pthread_barrier_init(pthread_barrier_t *b,const pthread_barrierattr_t *attr,unsigned count) {
    if (!count) return EINVAL;
    if (attr && *attr!=0 && *attr!=1) return EINVAL;
    pthread_mutex_init(&b->lock,NULL);
    b->cond=b->waiting=b->generation=0;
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
typedef uint32_t pthread_rwlock_t;
typedef int pthread_rwlockattr_t;
typedef uint32_t pthread_spinlock_t;
#define PTHREAD_RWLOCK_INITIALIZER 0
static inline int pthread_rwlockattr_init(int *a) { *a=0; return 0; }
static inline int pthread_rwlockattr_destroy(int *a) { (void)a; return 0; }
static inline int pthread_rwlockattr_getpshared(const int *a,int *v) { *v=*a; return 0; }
static inline int pthread_rwlockattr_setpshared(int *a,int v) {
    if (v!=0 && v!=1) return EINVAL;
    *a=v;
    return 0;
}
static inline int pthread_barrierattr_init(int *a) { return pthread_rwlockattr_init(a); }
static inline int pthread_barrierattr_destroy(int *a) { return pthread_rwlockattr_destroy(a); }
static inline int pthread_barrierattr_getpshared(const int *a,int *v) { return pthread_rwlockattr_getpshared(a,v); }
static inline int pthread_barrierattr_setpshared(int *a,int v) { return pthread_rwlockattr_setpshared(a,v); }
static inline int pthread_rwlock_init(pthread_rwlock_t *l,const int *a) {
    if (a && *a!=0 && *a!=1) return EINVAL;
    *l=0;
    return 0;
}
static inline int pthread_rwlock_destroy(pthread_rwlock_t *l) {
    return __atomic_load_n(l,__ATOMIC_RELAXED) ? EBUSY : 0;
}
// UINT32_MAX denotes an exclusive owner. Contended acquisitions sleep.
static inline int yarix_rw_take(uint32_t *l,int write,int attempt,const struct timespec *until) {
    for (;;) {
        uint32_t v=__atomic_load_n(l,__ATOMIC_RELAXED);
        if (!v || (!write && v!=UINT32_MAX)) {
            if (v==UINT32_MAX-1) return EAGAIN;
            if (__atomic_compare_exchange_n(l,&v,write ? UINT32_MAX : v+1,0,
                                            __ATOMIC_ACQUIRE,__ATOMIC_RELAXED)) return 0;
        } else if (attempt) return EBUSY;
        else if (until) {
            int rc=yarix_timed_wait_word(l,v,CLOCK_REALTIME,until->tv_sec,until->tv_nsec);
            if (rc && rc!=EINTR) return rc;
        } else yarix_wait_word(l,v);
    }
}
static inline int pthread_rwlock_rdlock(uint32_t *l) { return yarix_rw_take(l,0,0,NULL); }
static inline int pthread_rwlock_wrlock(uint32_t *l) { return yarix_rw_take(l,1,0,NULL); }
static inline int pthread_rwlock_tryrdlock(uint32_t *l) { return yarix_rw_take(l,0,1,NULL); }
static inline int pthread_rwlock_trywrlock(uint32_t *l) { return yarix_rw_take(l,1,1,NULL); }
static inline int pthread_rwlock_timedrdlock(uint32_t *l,const struct timespec *t) { return yarix_rw_take(l,0,0,t); }
static inline int pthread_rwlock_timedwrlock(uint32_t *l,const struct timespec *t) { return yarix_rw_take(l,1,0,t); }
static inline int pthread_rwlock_unlock(uint32_t *l) {
    uint32_t v=__atomic_load_n(l,__ATOMIC_RELAXED);
    for (;;) {
        if (!v) return EPERM;
        uint32_t next=v==UINT32_MAX ? 0 : v-1;
        if (__atomic_compare_exchange_n(l,&v,next,0,__ATOMIC_RELEASE,__ATOMIC_RELAXED)) {
            if (!next) yarix_wake_word(l,INT32_MAX);
            return 0;
        }
    }
}
static inline int pthread_spin_init(uint32_t *l,int shared) { return pthread_rwlock_init(l,&shared); }
static inline int pthread_spin_destroy(uint32_t *l) { return pthread_rwlock_destroy(l); }
static inline int pthread_spin_lock(uint32_t *l) { return pthread_rwlock_wrlock(l); }
static inline int pthread_spin_trylock(uint32_t *l) { return pthread_rwlock_trywrlock(l); }
static inline int pthread_spin_unlock(uint32_t *l) { return pthread_rwlock_unlock(l); }

#define PTHREAD_INHERIT_SCHED 0
#define PTHREAD_EXPLICIT_SCHED 1
#define PTHREAD_SCOPE_SYSTEM 0
#define PTHREAD_SCOPE_PROCESS 1
static inline int pthread_attr_getstacksize(const pthread_attr_t *a,size_t *v) {
    *v=a->stack ? a->stack : 256*1024;
    return 0;
}
static inline int pthread_attr_getscope(const pthread_attr_t *a,int *v) { (void)a; *v=0; return 0; }
static inline int pthread_attr_setscope(pthread_attr_t *a,int v) { (void)a; return v==0 ? 0 : v==1 ? ENOTSUP : EINVAL; }
static inline int pthread_attr_getdetachstate(const pthread_attr_t *a,int *v) { *v=a->detached; return 0; }
static inline int pthread_attr_getinheritsched(const pthread_attr_t *a,int *v) { *v=a->explicit_sched; return 0; }
static inline int pthread_attr_setinheritsched(pthread_attr_t *a,int v) {
    if (v!=0 && v!=1) return EINVAL;
    a->explicit_sched=v;
    return 0;
}
static inline int pthread_attr_getschedpolicy(const pthread_attr_t *a,int *v) { *v=a->policy; return 0; }
static inline int pthread_attr_setschedpolicy(pthread_attr_t *a,int v) {
    if (v<0 || v>2) return EINVAL;
    a->policy=v;
    return 0;
}
static inline int pthread_attr_getschedparam(const pthread_attr_t *a,struct sched_param *p) {
    p->sched_priority=a->priority;
    return 0;
}
static inline int pthread_attr_setschedparam(pthread_attr_t *a,const struct sched_param *p) {
    int v=p->sched_priority;
    if (v<sched_get_priority_min(a->policy) || v>sched_get_priority_max(a->policy)) return EINVAL;
    a->priority=v;
    return 0;
}
static inline int pthread_getschedparam(pthread_t id,int *policy,struct sched_param *p) {
    uint64_t mode=0;
    int rc=yarix_thread_policy(id,false,&mode);
    if (rc) return rc;
    *policy=mode&255;
    p->sched_priority=mode>>8;
    return 0;
}
static inline int pthread_setschedparam(pthread_t id,int policy,const struct sched_param *p) {
    if (policy<0 || policy>2 || !p) return EINVAL;
    uint64_t mode=((uint64_t)p->sched_priority<<8) | policy;
    return yarix_thread_policy(id,true,&mode);
}
static inline int pthread_setschedprio(pthread_t id,int priority) {
    struct sched_param p={priority};
    int policy;
    struct sched_param old;
    int rc=pthread_getschedparam(id,&policy,&old);
    return rc ? rc : pthread_setschedparam(id,policy,&p);
}
#ifdef __cplusplus
}
#endif
