#include <aio.h>
#include <errno.h>
#include <grp.h>
#include <pthread.h>
#include <pwd.h>
#include <stdio.h>
#include <string.h>
#include <sys/shm.h>
#include <sys/wait.h>
#include <unistd.h>
#define CHECK(x) do { if (!(x)) { fprintf(stderr,"phase16 line %d errno %d\n",__LINE__,errno); return 1; } } while (0)

static volatile sig_atomic_t seen;
static void receive(int sig, siginfo_t *info, void *ctx) {
    (void)ctx;
    if (sig==SIGURG && info->si_code==SI_QUEUE) seen=info->si_value.sival_int;
}
static void *wait_directed(void *arg) {
    sigset_t *mask=arg;
    struct timespec limit={5,0};
    siginfo_t info;
    int rc=sigtimedwait(mask,&info,&limit);
    return rc==SIGUSR2 && info.si_pid==getpid() ? NULL : (void *)1;
}
static void *spawn(void *arg) {
    (void)arg;
    pid_t pid=fork();
    if (pid==0) _exit(37);
    int status;
    return pid>0 && waitpid(pid,&status,0)==pid && WIFEXITED(status) &&
        WEXITSTATUS(status)==37 ? NULL : (void *)1;
}
int main(void) {
    time_t epoch=-1;
    struct tm t;
    CHECK(gmtime_r(&epoch,&t) && t.tm_year==69 && t.tm_mon==11 && t.tm_mday==31 && t.tm_sec==59);
    epoch=951782400;
    CHECK(gmtime_r(&epoch,&t) && t.tm_year==100 && t.tm_mon==1 && t.tm_mday==29 && t.tm_yday==59);
    char date[26];
    CHECK(asctime_r(&t,date) && !strcmp(date,"Tue Feb 29 00:00:00 2000\n"));
    CHECK(localtime_r(&epoch,&t) && mktime(&t)==epoch);
    struct timespec ts={0,1000000000};
    CHECK(clock_settime(CLOCK_REALTIME,&ts)<0 && errno==EINVAL);
    ts.tv_nsec=0;
    CHECK(clock_settime(CLOCK_REALTIME,&ts)<0 && errno==EPERM);
    CHECK(sysconf(_SC_THREAD_STACK_MIN)==PTHREAD_STACK_MIN);
    CHECK(!sched_rr_get_interval(0,&ts) && ts.tv_nsec>0);
    CHECK(getpwnam("nobody") && getpwnam("nobody")->pw_uid==65534);
    CHECK(getgrgid(1000) && !strcmp(getgrgid(1000)->gr_name,"user"));
    struct sigaction sa={.sa_sigaction=receive,.sa_flags=SA_SIGINFO};
    CHECK(!sigaction(SIGURG,&sa,NULL));
    CHECK(!sighold(SIGURG) && !sigqueue(getpid(),SIGURG,(union sigval){.sival_int=73}));
    CHECK(!seen && !sigrelse(SIGURG) && seen==73);
    sigset_t mask=0;
    int sig;
    CHECK(!sigaddset(&mask,SIGUSR2) && !sighold(SIGUSR2) && !raise(SIGUSR2));
    CHECK(!sigwait(&mask,&sig) && sig==SIGUSR2 && !sigrelse(SIGUSR2));
    CHECK(!sighold(SIGUSR2));
    pid_t parent=getpid(), child=fork();
    CHECK(child>=0);
    if (!child) _exit(sigqueue(parent,SIGUSR2,(union sigval){.sival_int=41}) ? 1 : 0);
    siginfo_t info;
    ts=(struct timespec){3,0};
    CHECK(sigtimedwait(&mask,&info,&ts)==SIGUSR2);
    CHECK(info.si_pid==child && info.si_uid==getuid() && info.si_code==SI_QUEUE && info.si_value.sival_int==41);
    int status;
    CHECK(waitpid(child,&status,0)==child && status==0);
    ts=(struct timespec){0,0};
    CHECK(sigtimedwait(&mask,&info,&ts)==-1 && errno==EAGAIN);
    CHECK(!sigrelse(SIGUSR2));
    pthread_rwlock_t lock=PTHREAD_RWLOCK_INITIALIZER;
    CHECK(!pthread_rwlock_rdlock(&lock) && pthread_rwlock_trywrlock(&lock)==EBUSY);
    CHECK(!pthread_rwlock_unlock(&lock) && !pthread_rwlock_destroy(&lock));
    pthread_condattr_t ca;
    clockid_t selected;
    CHECK(!pthread_condattr_init(&ca) && !pthread_condattr_setclock(&ca,CLOCK_MONOTONIC));
    CHECK(!pthread_condattr_getclock(&ca,&selected) && selected==CLOCK_MONOTONIC);
    pthread_cond_t cond;
    pthread_mutex_t mutex=PTHREAD_MUTEX_INITIALIZER;
    CHECK(!pthread_cond_init(&cond,&ca) && !pthread_condattr_destroy(&ca));
    CHECK(!pthread_mutex_lock(&mutex) && !clock_gettime(CLOCK_MONOTONIC,&ts));
    CHECK(pthread_cond_timedwait(&cond,&mutex,&ts)==ETIMEDOUT);
    CHECK(!pthread_mutex_unlock(&mutex) && !pthread_cond_destroy(&cond));
    pthread_t worker;
    void *result;
    CHECK(!sighold(SIGUSR2));
    CHECK(!pthread_create(&worker,NULL,wait_directed,&mask));
    int policy;
    struct sched_param param;
    CHECK(!pthread_getschedparam(worker,&policy,&param) && policy==SCHED_OTHER);
    CHECK(!pthread_setschedparam(worker,policy,&param));
    CHECK(!pthread_kill(worker,SIGUSR2));
    CHECK(!pthread_join(worker,&result) && !result);
    CHECK(!sigrelse(SIGUSR2));
    CHECK(!pthread_create(&worker,NULL,spawn,NULL));
    CHECK(!pthread_join(worker,&result) && !result);
    int id=shmget(IPC_PRIVATE,4096,0600);
    CHECK(id>=0);
    int *shared=shmat(id,NULL,0);
    CHECK(shared!=(void *)-1);
    *shared=39;
    struct shmid_ds meta;
    CHECK(!shmctl(id,IPC_STAT,&meta) && meta.shm_segsz==4096);
    child=fork();
    CHECK(child>=0);
    if (!child) {
        int *view=shmat(id,NULL,0);
        if (view==(void *)-1 || *view!=39) _exit(1);
        *view=40;
        _exit(shmdt(view) ? 2 : 0);
    }
    CHECK(waitpid(child,&status,0)==child && status==0 && *shared==40);
    CHECK(!shmctl(id,IPC_RMID,NULL) && *shared==40 && !shmdt(shared));
    int fd=open("/data/p16-io",O_CREAT|O_TRUNC|O_RDWR,0600);
    CHECK(fd>=0);
    char buf[5]="read";
    struct aiocb cb={.aio_fildes=fd,.aio_buf=buf,.aio_nbytes=4,.aio_sigevent={.sigev_notify=SIGEV_NONE}};
    const struct aiocb *one[]={&cb};
    CHECK(!aio_write(&cb) && !aio_suspend(one,1,NULL));
    CHECK(!aio_error(&cb) && aio_return(&cb)==4);
    CHECK(aio_return(&cb)==-1 && errno==EINVAL);
    cb.aio_lio_opcode=LIO_READ;
    struct aiocb *list[]={&cb};
    buf[0]=0;
    CHECK(!lio_listio(LIO_WAIT,list,1,NULL) && aio_return(&cb)==4 && !strcmp(buf,"read"));
    CHECK(!aio_fsync(O_SYNC,&cb) && !aio_suspend(one,1,NULL));
    CHECK(aio_return(&cb)==0);
    CHECK(aio_cancel(fd,NULL)==AIO_ALLDONE);
    cb.aio_reqprio=-1;
    CHECK(aio_read(&cb)==-1 && errno==EINVAL);
    CHECK(!close(fd) && !unlink("/data/p16-io"));
    puts("phase16 PASS");
    return 0;
}
