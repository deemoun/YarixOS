#include <sys/mman.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <sched.h>
#include <semaphore.h>
#include <time.h>
#include <unistd.h>
#define CHECK(x) do { if (!(x)) { fprintf(stderr,"phase15_vm line %d errno %d\n", __LINE__, errno); return 1; } } while (0)
static sem_t alarmed;
static void callback(union sigval v) { sem_post(v.sival_ptr); }
static void tick(int sig) { if (sig == SIGALRM) sem_post(&alarmed); }
int main(void) {
    int fd = open("/dev/zero",O_RDWR);
    char byte = 23;
    CHECK(fd >= 0 && read(fd,&byte,1)==1 && !byte && write(fd,&byte,1)==1);
    char *p = mmap(NULL,4096,3,MAP_PRIVATE,fd,0);
    CHECK(p != MAP_FAILED && !p[0]);
    p[0] = 5;
    CHECK(!msync(p,4096,MS_SYNC));
    CHECK(!mlock(p+1,16));
    CHECK(madvise(p,4096,MADV_DONTNEED)==-1 && errno==EINVAL);
    CHECK(!munlock(p,4096));
    CHECK(mmap(p,4096,3,MAP_FIXED|MAP_PRIVATE|MAP_ANONYMOUS,-1,0)==p && !p[0]);
    CHECK(!munmap(p,4096) && !close(fd));
    int flags = MAP_PRIVATE | MAP_ANONYMOUS;
    p = mmap(NULL,12288,3,flags,-1,0);
    CHECK(p != MAP_FAILED);
    p[0] = 1; p[4096] = 2; p[8192] = 3;
    CHECK(mmap(p+4096,4096,3,MAP_FIXED|MAP_PRIVATE,-1,0)==MAP_FAILED);
    CHECK(p[4096]==2);
    CHECK(mmap(p+4096,4096,3,MAP_FIXED|flags,-1,0)==p+4096);
    CHECK(p[0]==1 && !p[4096] && p[8192]==3);
    CHECK(!munmap(p,12288));
    int shm = shm_open("phase15-map",O_CREAT|O_RDWR,0600);
    CHECK(shm >= 0 && !shm_unlink("phase15-map") && !ftruncate(shm,1024));
    char *shared = mmap(NULL,1024,3,MAP_SHARED,shm,0);
    CHECK(shared != MAP_FAILED);
    shared[0] = 42;
    char *snapshot = mmap(NULL,1024,3,MAP_PRIVATE,shm,0);
    CHECK(snapshot != MAP_FAILED && snapshot[0] == 42);
    snapshot[0] = 23;
    CHECK(!msync(snapshot,1024,MS_SYNC) && shared[0] == 42);
    CHECK(!munmap(snapshot,1024) && !munmap(shared,1024) && !close(shm));
    struct timespec ts;
    CHECK(!clock_gettime(CLOCK_PROCESS_CPUTIME_ID,&ts));
    CHECK(!clock_gettime(CLOCK_THREAD_CPUTIME_ID,&ts));
    CHECK(!clock_getres(CLOCK_THREAD_CPUTIME_ID,&ts) && ts.tv_nsec>0);
    struct sched_param sp;
    CHECK(!sched_getparam(0,&sp) && !sp.sched_priority);
    CHECK(sched_getscheduler(0)==SCHED_OTHER && !sched_setparam(0,&sp));
    CHECK(sched_get_priority_min(SCHED_FIFO)==1 && sched_get_priority_max(SCHED_RR)==99);
    sp.sched_priority = 100;
    CHECK(sched_setscheduler(0,SCHED_FIFO,&sp)==-1 && errno==EINVAL);
    sp.sched_priority = 2;
    if (sched_setscheduler(0,SCHED_RR,&sp)<0) {
        CHECK(errno==EPERM);
    } else {
        CHECK(sched_getscheduler(0)==SCHED_RR && !sched_getparam(0,&sp) && sp.sched_priority==2);
        sp.sched_priority = 0;
        CHECK(sched_setscheduler(0,SCHED_OTHER,&sp)==SCHED_RR);
    }
    CHECK(!sem_init(&alarmed,0,0) && signal(SIGALRM,tick)!=SIG_ERR);
    timer_t timer;
    CHECK(!timer_create(CLOCK_MONOTONIC,NULL,&timer));
    struct itimerspec spec = {{0,10000000},{0,10000000}};
    CHECK(!timer_settime(timer,0,&spec,NULL));
    CHECK(!clock_gettime(CLOCK_REALTIME,&ts));
    ts.tv_sec += 3;
    CHECK(!sem_timedwait(&alarmed,&ts) && !sem_timedwait(&alarmed,&ts));
    CHECK(!timer_gettime(timer,&spec) && spec.it_interval.tv_nsec==10000000);
    CHECK(!timer_delete(timer));
    CHECK(timer_gettime(timer,&spec)==-1 && errno==EINVAL);
    sigset_t mask, old, pending;
    CHECK(!sigemptyset(&mask) && !sigaddset(&mask,SIGALRM));
    CHECK(!sigprocmask(SIG_BLOCK,&mask,&old));
    CHECK(!timer_create(CLOCK_MONOTONIC,NULL,&timer));
    spec = (struct itimerspec){{0,10000000},{0,10000000}};
    CHECK(!timer_settime(timer,0,&spec,NULL));
    CHECK(!nanosleep(&(struct timespec){0,150000000},NULL));
    CHECK(!sigpending(&pending) && sigismember(&pending,SIGALRM)==1);
    CHECK(timer_getoverrun(timer)>0 && !timer_delete(timer));
    CHECK(!sigprocmask(SIG_SETMASK,&old,NULL));
    sem_t done;
    struct sigevent ev = {.sigev_notify=SIGEV_THREAD,.sigev_notify_function=callback,
                           .sigev_value.sival_ptr=&done};
    CHECK(!sem_init(&done,0,0) && !timer_create(CLOCK_MONOTONIC,&ev,&timer));
    spec = (struct itimerspec){{0,0},{0,10000000}};
    CHECK(!timer_settime(timer,0,&spec,NULL));
    CHECK(!sem_timedwait(&done,&ts) && !timer_delete(timer));
    puts("phase15_vm PASS");
    return 0;
}
