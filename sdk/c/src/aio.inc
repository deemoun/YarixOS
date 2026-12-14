// One on-demand worker serializes requests, including flushes. All completion
// state is published under aio_lock before callbacks can recycle the aiocb.
#include <aio.h>
enum { IO_FLUSH=3, IO_DATA, IO_LIMIT=AIO_MAX };
enum { IO_QUEUED=1, IO_RUNNING, IO_DONE, IO_REAPED };
struct io_batch {
    struct sigevent event;
    int remaining, failed, wait;
};
struct io_job { struct aiocb *cb; int op; struct io_batch *batch; };
static struct io_job jobs[IO_LIMIT];
static int job_count, worker_active;
static pthread_mutex_t aio_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t aio_changed = PTHREAD_COND_INITIALIZER;

static void io_unlock(void *lock) { pthread_mutex_unlock(lock); }
static void io_complete(int index, ssize_t result, int error) {
    struct io_job job = jobs[index];
    struct aiocb *cb = job.cb;
    struct sigevent event = job.batch ? (struct sigevent){.sigev_notify=SIGEV_NONE} : cb->aio_sigevent;
    cb->_result = result;
    cb->_error = error;
    cb->_state = IO_DONE;
    memmove(jobs+index,jobs+index+1,(--job_count-index)*sizeof(*jobs));
    struct io_batch *b = job.batch;
    if (b && error) b->failed = 1;
    int notify = b && !--b->remaining && !b->wait;
    pthread_cond_broadcast(&aio_changed);
    pthread_mutex_unlock(&aio_lock);
    if (!b) timer_dispatch(event);
    if (notify) { timer_dispatch(b->event); free(b); }
}
static void *io_worker(void *unused) {
    (void)unused;
    for (;;) {
        pthread_mutex_lock(&aio_lock);
        if (!job_count) { worker_active=0; pthread_mutex_unlock(&aio_lock); return NULL; }
        struct io_job job = jobs[0];
        struct aiocb *cb = job.cb;
        cb->_state = IO_RUNNING;
        pthread_mutex_unlock(&aio_lock);
        ssize_t n;
        switch (job.op) {
        case LIO_READ: n=pread(cb->aio_fildes,(void *)cb->aio_buf,cb->aio_nbytes,cb->aio_offset); break;
        case LIO_WRITE: {
            int flags=fcntl(cb->aio_fildes,F_GETFL);
            if (flags<0) n=-1;
            else if (flags&O_APPEND) n=write(cb->aio_fildes,(const void *)cb->aio_buf,cb->aio_nbytes);
            else n=pwrite(cb->aio_fildes,(const void *)cb->aio_buf,cb->aio_nbytes,cb->aio_offset);
            break;
        }
        case IO_DATA: n=fdatasync(cb->aio_fildes); break;
        default: n=fsync(cb->aio_fildes);
        }
        int error = n<0 ? errno : 0;
        pthread_mutex_lock(&aio_lock);
        io_complete(0,n,error);
    }
}
static int io_submit(struct aiocb *const list[], int n, int op, struct io_batch *batch) {
    if (!list || n<1 || n>IO_LIMIT) return time_error(EINVAL);
    pthread_mutex_lock(&aio_lock);
    int start = job_count, err = 0;
    for (int i=0;i<n;i++) {
        struct aiocb *cb=list[i];
        if (!cb && batch) continue;
        if (!cb) { err=EINVAL; break; }
        int kind=batch ? cb->aio_lio_opcode : op;
        if (batch && kind==LIO_NOP) continue;
        if (batch && kind!=LIO_READ && kind!=LIO_WRITE) {
            cb->_state=IO_DONE;
            cb->_error=EINVAL;
            cb->_result=-1;
            err=EIO;
            break;
        }
        if (kind<IO_FLUSH && cb->aio_reqprio) { err=EINVAL; break; }
        if (job_count==IO_LIMIT) { err=EAGAIN; break; }
        for (int j=0;j<job_count;j++) if (jobs[j].cb==cb) err=EINVAL;
        if (err) break;
        jobs[job_count++]=(struct io_job){cb,kind,batch};
    }
    if (!err && !worker_active && job_count) {
        pthread_t worker;
        pthread_attr_t attr={.detached=PTHREAD_CREATE_DETACHED};
        err=pthread_create(&worker,&attr,io_worker,NULL);
        worker_active=!err;
    }
    if (err) {
        job_count=start;
        pthread_mutex_unlock(&aio_lock);
        return time_error(err);
    }
    for (int i=start;i<job_count;i++) jobs[i].cb->_state=IO_QUEUED;
    if (batch) batch->remaining=job_count-start;
    int empty = start==job_count;
    pthread_mutex_unlock(&aio_lock);
    if (empty && batch && !batch->wait) { timer_dispatch(batch->event); free(batch); }
    return 0;
}
int aio_read(struct aiocb *cb) { return io_submit(&cb,1,LIO_READ,NULL); }
int aio_write(struct aiocb *cb) { return io_submit(&cb,1,LIO_WRITE,NULL); }
int aio_fsync(int op,struct aiocb *cb) {
    if (op!=O_SYNC && op!=O_DSYNC) return time_error(EINVAL);
    if (!cb) return time_error(EINVAL);
    if (fcntl(cb->aio_fildes,F_GETFL)<0) return -1;
    return io_submit(&cb,1,op==O_SYNC ? IO_FLUSH : IO_DATA,NULL);
}
int aio_error(const struct aiocb *cb) {
    if (!cb) return time_error(EINVAL);
    pthread_mutex_lock(&aio_lock);
    int e=cb->_state==IO_DONE ? cb->_error :
        cb->_state==IO_RUNNING || cb->_state==IO_QUEUED ? EINPROGRESS : time_error(EINVAL);
    pthread_mutex_unlock(&aio_lock);
    return e;
}
ssize_t aio_return(struct aiocb *cb) {
    pthread_mutex_lock(&aio_lock);
    ssize_t n=-1;
    if (cb && cb->_state==IO_DONE) {
        cb->_state=IO_REAPED;
        n=cb->_result;
        if (n<0) errno=cb->_error;
    } else errno=EINVAL;
    pthread_mutex_unlock(&aio_lock);
    return n;
}
int aio_cancel(int fd,struct aiocb *cb) {
    if (fcntl(fd,F_GETFL)<0) return -1;
    if (cb && cb->aio_fildes!=fd) return time_error(EINVAL);
    int rc=AIO_ALLDONE;
    pthread_mutex_lock(&aio_lock);
    for (int i=job_count-1;i>=0;i--) {
        struct aiocb *item=jobs[i].cb;
        if (item->aio_fildes!=fd || (cb && cb!=item)) continue;
        if (item->_state==IO_RUNNING) { rc=AIO_NOTCANCELED; continue; }
        io_complete(i,-1,ECANCELED);
        rc=AIO_CANCELED;
        pthread_mutex_lock(&aio_lock);
        if (cb) break;
        if (i>job_count) i=job_count;
    }
    pthread_mutex_unlock(&aio_lock);
    return rc;
}
int aio_suspend(const struct aiocb *const list[],int n,const struct timespec *timeout) {
    if (!list || n<=0) return time_error(EINVAL);
    struct timespec deadline;
    if (timeout) {
        long duration=to_ns(*timeout), now=timer_now(CLOCK_REALTIME);
        if (duration<0 || now<0 || duration>INT64_MAX-now) return time_error(EINVAL);
        deadline=from_ns(now+duration);
    }
    pthread_mutex_lock(&aio_lock);
    int rc=0;
    pthread_cleanup_push(io_unlock,&aio_lock);
    while (!rc) {
        int pending=0;
        for (int i=0;i<n;i++) if (list[i]) {
            if (list[i]->_state==IO_DONE) { pending=0; break; }
            pending=1;
        }
        if (!pending) break;
        rc=pthread_cond_timedwait(&aio_changed,&aio_lock,timeout ? &deadline : NULL);
    }
    pthread_cleanup_pop(1);
    return rc ? time_error(rc==ETIMEDOUT ? EAGAIN : rc) : 0;
}
int lio_listio(int mode,struct aiocb *const list[],int n,struct sigevent *event) {
    if (mode!=LIO_WAIT && mode!=LIO_NOWAIT) return time_error(EINVAL);
    struct io_batch *b=calloc(1,sizeof *b);
    if (!b) return time_error(EAGAIN);
    b->wait=mode==LIO_WAIT;
    b->event=event && !b->wait ? *event : (struct sigevent){.sigev_notify=SIGEV_NONE};
    if (io_submit(list,n,0,b)) { free(b); return -1; }
    if (mode==LIO_NOWAIT) return 0;
    pthread_mutex_lock(&aio_lock);
    pthread_cleanup_push(io_unlock,&aio_lock);
    while (b->remaining) pthread_cond_wait(&aio_changed,&aio_lock);
    pthread_cleanup_pop(0);
    pthread_mutex_unlock(&aio_lock);
    int failed=b->failed;
    free(b);
    return failed ? time_error(EIO) : 0;
}
