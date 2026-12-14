// Same per-user namespace and shared futex backing as named semaphores.
#include <mqueue.h>
#include "mqueue_layout.h"
struct mq_handle {
    struct queue *q;
    unsigned capacity, size;
    int flags;
};
static struct mq_handle queues[64];
static pthread_mutex_t queue_table = PTHREAD_MUTEX_INITIALIZER;
static int mq_error(int e) { errno = e; return -1; }
static size_t mq_bytes(unsigned n, unsigned size) { return sizeof(struct queue) + n * size; }
static struct mq_handle mq_lookup(int id) {
    struct mq_handle h = {0};
    pthread_mutex_lock(&queue_table);
    if ((unsigned)id < 64) h = queues[id];
    pthread_mutex_unlock(&queue_table);
    if (!h.q) errno = EBADF;
    return h;
}
// A PID lock can be reclaimed on the next access after a process dies.
// A slot is published by one release store after its payload is complete.
// Recover count from these commit records, never from a partial copy.
static int mq_dead(uint32_t pid) {
    return pid && pid <= INT32_MAX && kill((pid_t)pid,0) < 0 && errno == ESRCH;
}
static void mq_changed(struct queue *q) {
    __atomic_add_fetch(&q->changed,1,__ATOMIC_RELEASE);
    yarix_wake_word(&q->changed,INT32_MAX);
}
static void mq_lock(struct queue *q) {
    uint32_t me = getpid(), owner = 0;
    while (!__atomic_compare_exchange_n(&q->lock,&owner,me,0,__ATOMIC_ACQUIRE,__ATOMIC_RELAXED)) {
        if (owner != me && mq_dead(owner)) {
            if (__atomic_compare_exchange_n(&q->lock,&owner,me,0,__ATOMIC_ACQUIRE,__ATOMIC_RELAXED)) {
                unsigned count = 0;
                for (unsigned i=0; i<MQ_SLOTS; i++)
                    count += __atomic_load_n(&q->published[i],__ATOMIC_ACQUIRE) != 0;
                __atomic_store_n(&q->count,count,__ATOMIC_RELAXED);
                mq_changed(q);
                break;
            }
        } else {
            yarix_wait_word(&q->lock,owner);
        }
        owner = 0;
    }
}
static void mq_unlock(struct queue *q) {
    __atomic_store_n(&q->lock,0,__ATOMIC_RELEASE);
    yarix_wake_word(&q->lock,1);
}
int mq_unlink(const char *name) {
    char path[192];
    return ipc_path(path, "mq", name) ? -1 : unlink(path);
}
static pthread_once_t mq_hooks;
static int mq_hook_error;
static void mq_child(void);
static void mq_install_hooks(void) {
    mq_hook_error = pthread_atfork(NULL,NULL,mq_child);
}
mqd_t mq_open(const char *name, int flags, ...) {
    pthread_once(&mq_hooks,mq_install_hooks);
    if (mq_hook_error) return mq_error(mq_hook_error);
    char path[192];
    if (ipc_path(path, "mq", name)) return -1;
    if ((flags & 3) == 3 || flags & ~(3|O_CREAT|O_EXCL|O_NONBLOCK|O_CLOEXEC))
        return mq_error(EINVAL);
    int fd = -1, created = 0;
    long n = 10, size = MQ_BYTES;
    if (flags & O_CREAT) {
        va_list ap;
        va_start(ap, flags);
        mode_t mode = va_arg(ap, mode_t);
        struct mq_attr *a = va_arg(ap, struct mq_attr *);
        va_end(ap);
        fd = open(path, O_CREAT|O_EXCL|O_RDWR|O_CLOEXEC, mode);
        if (fd < 0 && ((flags & O_EXCL) || errno != EEXIST)) return -1;
        if (fd >= 0) {
            created = 1;
            if (a) { n = a->mq_maxmsg; size = a->mq_msgsize; }
            if (n < 1 || n > MQ_SLOTS || size < 1 || size > MQ_BYTES) {
                errno = EINVAL;
                goto fail;
            }
            if (ftruncate(fd, mq_bytes(n, size))) goto fail;
        }
    }
    if (fd < 0) fd = open(path, O_RDWR|O_CLOEXEC);
    if (fd < 0) return -1;
    struct stat st;
    if (fstat(fd, &st)) goto fail;
    if (st.st_size < (off_t)sizeof(struct queue) || st.st_size > (off_t)mq_bytes(MQ_SLOTS, MQ_BYTES)) {
        errno = EAGAIN;
        goto fail;
    }
    struct queue *q = mmap(NULL, st.st_size, PROT_READ|PROT_WRITE, MAP_SHARED, fd, 0);
    if (q == MAP_FAILED) goto fail;
    if (created) {
        q->size = size;
        __atomic_store_n(&q->capacity, n, __ATOMIC_RELEASE);
    }
    n = __atomic_load_n(&q->capacity, __ATOMIC_ACQUIRE);
    size = q->size;
    if (n < 1 || n > MQ_SLOTS || size < 1 || size > MQ_BYTES || mq_bytes(n,size) != (size_t)st.st_size) {
        munmap(q, st.st_size);
        errno = EAGAIN;
        goto fail;
    }
    close(fd);
    mq_lock(q);
    if (mq_dead(q->owner)) q->owner = 0;
    for (unsigned i=0; i<64; i++) if (mq_dead(q->readers[i])) q->readers[i] = 0;
    mq_unlock(q);
    pthread_mutex_lock(&queue_table);
    for (int i = 0; i < 64; i++) {
        if (!queues[i].q) {
            queues[i] = (struct mq_handle){q, n, size, flags};
            pthread_mutex_unlock(&queue_table);
            return i;
        }
    }
    pthread_mutex_unlock(&queue_table);
    munmap(q, st.st_size);
    return mq_error(EMFILE);
fail: {
    int e = errno;
    close(fd);
    if (created) unlink(path);
    return mq_error(e);
}}
// Keep callbacks and signal numbers private. The mapped queue only carries
// a generation number and the registering PID, never executable pointers.
struct notification {
    struct queue *q;
    struct sigevent event;
    uint32_t generation, active;
    int canceled;
};
static struct notification notifications[64];
static void mq_child(void) {
    queue_table = (pthread_mutex_t)PTHREAD_MUTEX_INITIALIZER;
    memset(notifications,0,sizeof notifications);
}
static void *mq_watch(void *arg) {
    struct notification *n = arg;
    while (__atomic_load_n(&n->q->generation,__ATOMIC_ACQUIRE) == n->generation)
        yarix_wait_word(&n->q->generation,n->generation);
    struct sigevent ev = n->event;
    int deliver = !__atomic_load_n(&n->canceled,__ATOMIC_ACQUIRE);
    __atomic_store_n(&n->active,0,__ATOMIC_RELEASE);
    yarix_wake_word(&n->active,1);
    if (deliver && ev.sigev_notify == SIGEV_SIGNAL) raise(ev.sigev_signo);
    if (deliver && ev.sigev_notify == SIGEV_THREAD) ev.sigev_notify_function(ev.sigev_value);
    return NULL;
}
static void mq_trigger(struct queue *q) {
    q->owner = 0;
    __atomic_add_fetch(&q->generation,1,__ATOMIC_RELEASE);
    yarix_wake_word(&q->generation,INT32_MAX);
}
static void mq_cancel_watch(int id) {
    struct notification *n = &notifications[id];
    if (!__atomic_load_n(&n->active,__ATOMIC_ACQUIRE)) return;
    mq_lock(n->q);
    if (n->q->generation == n->generation) {
        __atomic_store_n(&n->canceled,1,__ATOMIC_RELEASE);
        mq_trigger(n->q);
    }
    mq_unlock(n->q);
    while (__atomic_load_n(&n->active,__ATOMIC_ACQUIRE)) yarix_wait_word(&n->active,1);
}
int mq_notify(mqd_t id, const struct sigevent *ev) {
    struct mq_handle h = mq_lookup(id);
    if (!h.q) return -1;
    if (ev && (ev->sigev_notify < 0 || ev->sigev_notify > SIGEV_THREAD ||
        (ev->sigev_notify == SIGEV_THREAD && !ev->sigev_notify_function) ||
        (ev->sigev_notify == SIGEV_SIGNAL && ev->sigev_signo && sigismember(&(sigset_t){0},ev->sigev_signo)<0)))
        return mq_error(EINVAL);
    pthread_mutex_lock(&queue_table);
    if (queues[id].q != h.q) {
        pthread_mutex_unlock(&queue_table);
        return mq_error(EBADF);
    }
    if (!ev) {
        mq_cancel_watch(id);
        pthread_mutex_unlock(&queue_table);
        return 0;
    }
    struct notification *n = &notifications[id];
    struct queue *q = h.q;
    mq_lock(q);
    int rc = EBUSY;
    if (mq_dead(q->owner)) q->owner = 0;
    if (!q->owner && !__atomic_load_n(&n->active,__ATOMIC_ACQUIRE)) {
        q->owner = getpid();
        *n = (struct notification){q,*ev,q->generation,1,0};
        pthread_attr_t a = {.detached=PTHREAD_CREATE_DETACHED};
        pthread_t worker;
        rc = pthread_create(&worker,&a,mq_watch,n);
        if (rc) { q->owner = 0; n->active = 0; }
    }
    mq_unlock(q);
    pthread_mutex_unlock(&queue_table);
    return rc ? mq_error(rc) : 0;
}
int mq_close(mqd_t id) {
    pthread_mutex_lock(&queue_table);
    if ((unsigned)id >= 64 || !queues[id].q) {
        pthread_mutex_unlock(&queue_table);
        return mq_error(EBADF);
    }
    struct mq_handle h = queues[id];
    mq_cancel_watch(id);
    queues[id].q = NULL;
    pthread_mutex_unlock(&queue_table);
    return munmap(h.q, mq_bytes(h.capacity, h.size));
}
int mq_setattr(mqd_t id, const struct mq_attr *a, struct mq_attr *old) {
    if (a && (a->mq_flags & ~O_NONBLOCK)) return mq_error(EINVAL);
    pthread_mutex_lock(&queue_table);
    if ((unsigned)id >= 64 || !queues[id].q) {
        pthread_mutex_unlock(&queue_table);
        return mq_error(EBADF);
    }
    struct mq_handle h = queues[id];
    if (a) queues[id].flags = (h.flags & ~O_NONBLOCK) | a->mq_flags;
    if (old) *old = (struct mq_attr){h.flags & O_NONBLOCK, h.capacity, h.size,
        __atomic_load_n(&h.q->count, __ATOMIC_RELAXED)};
    pthread_mutex_unlock(&queue_table);
    return 0;
}
int mq_getattr(mqd_t id, struct mq_attr *a) { return mq_setattr(id, NULL, a); }

struct mq_waiter { struct queue *q; int slot; };
static void mq_leave_receive(void *arg) {
    struct mq_waiter *w = arg;
    if (w->slot < 0) return;
    mq_lock(w->q);
    w->q->readers[w->slot] = 0;
    mq_unlock(w->q);
}
// Returns with the queue locked on success. Register the sequence before
// sleeping so neither cancellation nor a concurrent commit can be lost.
static int mq_acquire(struct mq_handle h, int send, const struct timespec *limit) {
    struct queue *q = h.q;
    for (;;) {
        pthread_testcancel();
        mq_lock(q);
        unsigned n = __atomic_load_n(&q->count,__ATOMIC_RELAXED);
        if (n > h.capacity) { mq_unlock(q); return mq_error(EIO); }
        if (send ? n < h.capacity : n != 0) return 0;
        if (h.flags & O_NONBLOCK) { mq_unlock(q); return mq_error(EAGAIN); }
        struct mq_waiter w = {q,-1};
        if (!send) {
            for (int i=0; i<64; i++) {
                if (!q->readers[i] || mq_dead(q->readers[i])) {
                    q->readers[i] = getpid();
                    w.slot = i;
                    break;
                }
            }
            if (w.slot < 0) { mq_unlock(q); return mq_error(EAGAIN); }
        }
        uint32_t seq = __atomic_load_n(&q->changed,__ATOMIC_ACQUIRE);
        mq_unlock(q);
        int rc = 0;
        pthread_cleanup_push(mq_leave_receive,&w);
        if (!yarix_cancel_condition((uintptr_t)&q->changed)) {
            if (limit) rc = yarix_timed_wait_word(&q->changed,seq,CLOCK_REALTIME,limit->tv_sec,limit->tv_nsec);
            else yarix_wait_word(&q->changed,seq);
        }
        yarix_cancel_condition(0);
        pthread_testcancel();
        pthread_cleanup_pop(1);
        if (rc && rc != EAGAIN) return mq_error(rc);
    }
}

int mq_timedsend(mqd_t id, const char *buf, size_t len, unsigned priority, const struct timespec *limit) {
    struct mq_handle h = mq_lookup(id);
    struct queue *q = h.q;
    if (!q || !(h.flags & 3)) return mq_error(EBADF);
    if (len > h.size) return mq_error(EMSGSIZE);
    if (priority >= MQ_PRIO_MAX) return mq_error(EINVAL);
    if (mq_acquire(h,1,limit)) return -1;
    unsigned i = 0;
    while (i < h.capacity && q->published[i]) i++;
    if (i == h.capacity) { mq_unlock(q); return mq_error(EIO); }
    memcpy(q->data + i*h.size,buf,len);
    q->length[i] = len;
    q->priority[i] = priority;
    if (++q->serial == 0) q->serial++;
    __atomic_store_n(&q->published[i],q->serial,__ATOMIC_RELEASE);
    unsigned count = __atomic_add_fetch(&q->count,1,__ATOMIC_RELAXED);
    struct sigevent local = {.sigev_notify=SIGEV_NONE};
    if (count == 1 && q->owner) {
        int waiting = 0;
        for (unsigned j=0; j<64; j++)
            if (q->readers[j] && !mq_dead(q->readers[j])) { waiting = 1; break; }
        if (!waiting) {
            // A local signal registration can be delivered on the sender
            // after releasing the queue. Suppress the watcher duplicate.
            struct notification *n = &notifications[id];
            if (q->owner == (uint32_t)getpid() && __atomic_load_n(&n->active,__ATOMIC_ACQUIRE)
                && n->q == q && n->generation == q->generation && n->event.sigev_notify == SIGEV_SIGNAL) {
                local = n->event;
                __atomic_store_n(&n->canceled,1,__ATOMIC_RELEASE);
            }
            mq_trigger(q);
        }
    }
    mq_changed(q);
    mq_unlock(q);
    if (local.sigev_notify == SIGEV_SIGNAL) {
        struct notification *n = &notifications[id];
        pthread_mutex_lock(&queue_table);
        while (__atomic_load_n(&n->active,__ATOMIC_ACQUIRE) &&
               __atomic_load_n(&n->canceled,__ATOMIC_ACQUIRE))
            yarix_wait_word(&n->active,1);
        pthread_mutex_unlock(&queue_table);
        raise(local.sigev_signo);
    }
    return 0;
}
int mq_send(mqd_t id, const char *buf, size_t len, unsigned priority) {
    return mq_timedsend(id,buf,len,priority,NULL);
}
ssize_t mq_timedreceive(mqd_t id, char *buf, size_t len, unsigned *priority, const struct timespec *limit) {
    struct mq_handle h = mq_lookup(id);
    struct queue *q = h.q;
    if (!q || (h.flags & 3) == O_WRONLY) return mq_error(EBADF);
    if (len < h.size) return mq_error(EMSGSIZE);
    if (mq_acquire(h,0,limit)) return -1;
    unsigned best = h.capacity;
    for (unsigned i=0; i<h.capacity; i++) {
        if (!q->published[i]) continue;
        if (best == h.capacity || q->priority[i] > q->priority[best] ||
            (q->priority[i] == q->priority[best] && q->published[i] < q->published[best])) best = i;
    }
    if (best == h.capacity) { mq_unlock(q); return mq_error(EIO); }
    unsigned bytes = q->length[best];
    if (bytes > h.size) { mq_unlock(q); return mq_error(EIO); }
    if (priority) *priority = q->priority[best];
    memcpy(buf,q->data+best*h.size,bytes);
    __atomic_store_n(&q->published[best],0,__ATOMIC_RELEASE);
    __atomic_sub_fetch(&q->count,1,__ATOMIC_RELAXED);
    mq_changed(q);
    mq_unlock(q);
    return bytes;
}
ssize_t mq_receive(mqd_t id, char *buf, size_t len, unsigned *priority) {
    return mq_timedreceive(id,buf,len,priority,NULL);
}
