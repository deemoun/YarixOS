#include <pthread.h>
#include <mqueue.h>
#include <sys/mman.h>
#include "../src/mqueue_layout.h"
#include <semaphore.h>
#include <signal.h>
#include <stdio.h>
#include <sys/wait.h>
#include <unistd.h>
#define CHECK(x) do { if (!(x)) { fprintf(stderr,"phase15 line %d errno %d\n", __LINE__, errno); return 1; } } while (0)
static unsigned char stack[SIGSTKSZ];
static volatile sig_atomic_t onstack;
static void handler(int sig) {
    stack_t s;
    uintptr_t p = (uintptr_t)&s;
    onstack = sig == SIGUSR1 && p >= (uintptr_t)stack && p < (uintptr_t)(stack+sizeof stack)
        && !sigaltstack(NULL,&s) && s.ss_flags == SS_ONSTACK;
}
static sem_t notified;
static void notify(union sigval v) { sem_post(v.sival_ptr); }
static int order;
static void record(void *arg) { order = 10*order + (uintptr_t)arg; }
static void prepare(void) { record((void *)1); }
static void parent(void) { record((void *)2); }
static void child(void) { record((void *)3); }
static void *worker(void *arg) {
    pthread_cleanup_push(record,(void *)4);
    pthread_cleanup_push(record,(void *)5);
    pthread_cancel(pthread_self());
    pthread_testcancel();
    pthread_cleanup_pop(0);
    pthread_cleanup_pop(0);
    return arg;
}
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t cond = PTHREAD_COND_INITIALIZER;
static int waiting;
static void unlock(void *arg) { pthread_mutex_unlock(arg); }
static void *waiter(void *arg) {
    pthread_mutex_lock(&lock);
    pthread_cleanup_push(unlock,&lock);
    waiting = 1;
    pthread_cond_broadcast(&cond);
    for (;;) pthread_cond_wait(&cond,&lock);
    pthread_cleanup_pop(1);
    return arg;
}
static sem_t gate, started;
static void *block(void *arg) {
    sem_post(&started);
    sem_wait(&gate);
    return arg;
}
static void *joiner(void *arg) {
    sem_post(&started);
    pthread_join((pthread_t)arg,NULL);
    return NULL;
}
static pthread_once_t once = PTHREAD_ONCE_INIT;
static int retried;
static void interrupted_init(void) {
    sem_post(&started);
    // No deferred cancellation point until the deadline.
    struct timespec delay = {5,0};
    nanosleep(&delay,NULL);
}
static void retry_init(void) { retried++; }
static void *async_worker(void *arg) {
    if (pthread_setcanceltype(PTHREAD_CANCEL_ASYNCHRONOUS,NULL)) {
        sem_post(&started);
        return arg;
    }
    pthread_once(&once,interrupted_init);
    return arg;
}
int main(void) {
    stack_t s = {stack,0,sizeof stack};
    struct sigaction sa = {handler,0,SA_ONSTACK};
    CHECK(!sigaltstack(&s,NULL) && !sigaction(SIGUSR1,&sa,NULL));
    CHECK(!raise(SIGUSR1) && onstack);
    CHECK(!pthread_atfork(prepare,parent,child));
    struct mq_attr attr = {O_NONBLOCK,3,8,0};
    char buf[8];
    unsigned pri;
    mq_unlink("/probe15");
    mqd_t q = mq_open("/probe15",O_CREAT|O_EXCL|O_RDWR|O_NONBLOCK,0600,&attr);
    CHECK(q >= 0);
    CHECK(mq_receive(q,buf,8,NULL) == -1 && errno == EAGAIN);
    CHECK(!mq_send(q,"a",1,1) && !mq_send(q,"b",1,2) && !mq_send(q,"c",1,2));
    CHECK(mq_send(q,"d",1,0) == -1 && errno == EAGAIN);
    CHECK(mq_receive(q,buf,8,&pri) == 1 && pri == 2 && *buf == 'b');
    CHECK(mq_receive(q,buf,8,NULL) == 1 && *buf == 'c');
    CHECK(mq_receive(q,buf,8,NULL) == 1 && *buf == 'a');
    attr.mq_flags = 0;
    CHECK(!mq_setattr(q,&attr,NULL));
    int status;
    pid_t pid = fork();
    CHECK(pid >= 0);
    if (!pid) {
        mqd_t other = mq_open("/probe15",O_WRONLY);
        _exit(order == 13 && other >= 0 && !mq_send(other,"x",1,1) ? 0 : 2);
    }
    CHECK(waitpid(pid,&status,0) == pid && status == 0 && order == 12);
    // Simulate an owner dying after publication and before count repair.
    char path[96];
    snprintf(path,sizeof path,"/data/.mq-%u-probe15",(unsigned)getuid());
    int fd = open(path,O_RDWR);
    CHECK(fd >= 0);
    size_t bytes = sizeof(struct queue)+3*8;
    struct queue *mapped = mmap(NULL,bytes,3,MAP_SHARED,fd,0);
    CHECK(mapped != MAP_FAILED);
    pid = fork();
    CHECK(pid >= 0);
    if (!pid) {
        __atomic_store_n(&mapped->lock,getpid(),__ATOMIC_RELEASE);
        __atomic_store_n(&mapped->count,3,__ATOMIC_RELAXED);
        _exit(0);
    }
    CHECK(waitpid(pid,&status,0)==pid && status==0);
    mqd_t reopened = mq_open("/probe15",O_RDWR);
    CHECK(reopened >= 0 && !mq_close(reopened));
    CHECK(!munmap(mapped,bytes) && !close(fd));
    CHECK(!mq_unlink("/probe15") && !mq_getattr(q,&attr) && attr.mq_curmsgs == 1);
    CHECK(mq_receive(q,buf,8,NULL) == 1 && *buf == 'x');
    struct timespec expired = {1,0};
    CHECK(mq_timedreceive(q,buf,8,NULL,&expired) == -1 && errno == ETIMEDOUT);
    struct sigevent ev = {.sigev_notify=SIGEV_THREAD,.sigev_notify_function=notify,
                           .sigev_value.sival_ptr=&notified};
    CHECK(!sem_init(&notified,0,0) && !mq_notify(q,&ev));
    CHECK(mq_notify(q,&ev)==-1 && errno==EBUSY);
    CHECK(!mq_send(q,"z",1,1));
    CHECK(!clock_gettime(CLOCK_REALTIME,&expired));
    expired.tv_sec+=2;
    CHECK(!sem_timedwait(&notified,&expired));
    CHECK(!mq_notify(q,&ev) && !mq_notify(q,NULL));
    CHECK(!mq_close(q));
    pthread_t t;
    void *result;
    CHECK(!pthread_create(&t,NULL,worker,NULL));
    CHECK(!pthread_join(t,&result) && result == PTHREAD_CANCELED && order == 121254);
    CHECK(!pthread_create(&t,NULL,waiter,NULL));
    pthread_mutex_lock(&lock);
    while (!waiting) pthread_cond_wait(&cond,&lock);
    CHECK(!pthread_cancel(t));
    pthread_mutex_unlock(&lock);
    CHECK(!pthread_join(t,&result) && result == PTHREAD_CANCELED);
    CHECK(!pthread_mutex_trylock(&lock));
    pthread_mutex_unlock(&lock);
    CHECK(!sem_init(&gate,0,0) && !sem_init(&started,0,0));
    CHECK(!pthread_create(&t,NULL,block,NULL) && !sem_wait(&started));
    // The worker remains asleep in the parent. Its stack and thread must
    // never resume in the child, and child writes must stay private.
    volatile int private_value = 7;
    pid = fork();
    CHECK(pid >= 0);
    if (!pid) { private_value = 9; _exit(private_value); }
    CHECK(waitpid(pid,&status,0)==pid && WEXITSTATUS(status)==9 && private_value==7);
    pthread_t other;
    CHECK(!pthread_create(&other,NULL,joiner,(void *)t) && !sem_wait(&started));
    CHECK(!pthread_cancel(other) && !pthread_join(other,&result) && result==PTHREAD_CANCELED);
    CHECK(!pthread_cancel(t) && !pthread_join(t,&result) && result==PTHREAD_CANCELED);
    int count;
    CHECK(!sem_getvalue(&gate,&count) && !count);
    CHECK(!sem_post(&gate) && !sem_trywait(&gate));
    CHECK(!pthread_create(&t,NULL,async_worker,NULL) && !sem_wait(&started));
    struct timespec start,end;
    CHECK(!clock_gettime(CLOCK_MONOTONIC,&start));
    CHECK(!pthread_cancel(t) && !pthread_join(t,&result) && result==PTHREAD_CANCELED);
    CHECK(!clock_gettime(CLOCK_MONOTONIC,&end) && end.tv_sec-start.tv_sec < 4);
    CHECK(!pthread_once(&once,retry_init) && retried==1);
    puts("phase15 PASS");
    return 0;
}
