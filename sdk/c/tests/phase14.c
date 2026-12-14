#include <sched.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <pty.h>
#include <semaphore.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>

#define CHECK(x) do { if (!(x)) { fprintf(stderr,"phase14 line %d errno %d\n",__LINE__,errno); return 1; } } while (0)
static volatile sig_atomic_t caught;
static void handler(int sig) { caught = sig; }
struct shared { pthread_mutex_t lock; sem_t ready; int value; };
static int reap(pid_t pid) {
    int status;
    pid_t got;
    do got=waitpid(pid,&status,0); while (got<0 && errno==EINTR);
    return got==pid && status==0;
}
static sem_t gate;
static void *cancel_worker(void *unused) {
    (void)unused;
    if (pthread_setcancelstate(PTHREAD_CANCEL_DISABLE,NULL)) return NULL;
    if (sem_wait(&gate)) return NULL;
    pthread_testcancel();
    if (pthread_setcancelstate(PTHREAD_CANCEL_ENABLE,NULL)) return NULL;
    pthread_testcancel();
    return NULL;
}
int main(void) {
    int release[2], report[2];
    CHECK(!pipe(release) && !pipe(report));
    pid_t parent=fork();
    CHECK(parent>=0);
    if (!parent) {
        pid_t grandchild=fork();
        if (grandchild) _exit(grandchild<0);
        char byte;
        if (read(release[0],&byte,1)==1) {
            byte=getppid()==1;
            (void)write(report[1],&byte,1);
        }
        _exit(0);
    }
    close(release[0]);
    close(report[1]);
    char orphan=0;
    CHECK(reap(parent) && write(release[1],"x",1)==1);
    CHECK(read(report[0],&orphan,1)==1 && orphan);
    close(release[1]);
    close(report[0]);
    struct sigaction action={handler,0,SA_RESTART};
    CHECK(!sigaction(SIGUSR1,&action,NULL));
    int data[2];
    CHECK(!pipe(data));
    pid_t sender=fork();
    CHECK(sender>=0);
    if (!sender) {
        struct timespec delay={0,50000000};
        nanosleep(&delay,NULL);
        CHECK(!kill(getppid(),SIGUSR1));
        nanosleep(&delay,NULL);
        _exit(write(data[1],"a",1)==1 ? 0 : 1);
    }
    close(data[1]);
    char payload;
    CHECK(read(data[0],&payload,1)==1 && payload=='a' && caught==SIGUSR1);
    close(data[0]);
    CHECK(reap(sender));
    pthread_t worker;
    void *result;
    CHECK(!sem_init(&gate,0,0));
    CHECK(!pthread_create(&worker,NULL,cancel_worker,NULL));
    CHECK(!pthread_cancel(worker) && !sem_post(&gate));
    CHECK(!pthread_join(worker,&result) && result==PTHREAD_CANCELED);
    pthread_mutexattr_t a;
    pthread_mutex_t m;
    CHECK(!pthread_mutexattr_init(&a));
    CHECK(!pthread_mutexattr_settype(&a,PTHREAD_MUTEX_RECURSIVE));
    CHECK(!pthread_mutex_init(&m,&a));
    CHECK(!pthread_mutex_lock(&m) && !pthread_mutex_lock(&m));
    CHECK(!pthread_mutex_unlock(&m) && pthread_mutex_destroy(&m)==EBUSY);
    CHECK(!pthread_mutex_unlock(&m) && !pthread_mutex_destroy(&m));
    CHECK(!pthread_mutexattr_settype(&a,PTHREAD_MUTEX_ERRORCHECK));
    CHECK(!pthread_mutexattr_setpshared(&a,PTHREAD_PROCESS_SHARED));
    CHECK(shm_open("/bad/name",O_CREAT|O_RDWR,0600)==-1 && errno==EINVAL);
    int fd=shm_open("/phase14",O_CREAT|O_EXCL|O_RDWR,0600);
    CHECK(fd>=0 && !ftruncate(fd,4096));
    CHECK(shm_open("/phase14",O_CREAT|O_EXCL|O_RDWR,0600)==-1 && errno==EEXIST);
    struct shared *s=mmap(NULL,4096,3,MAP_SHARED,fd,0);
    CHECK(s!=MAP_FAILED && !close(fd));
    CHECK(!pthread_mutex_init(&s->lock,&a) && !sem_init(&s->ready,1,0));
    CHECK(!pthread_mutex_lock(&s->lock));
    CHECK(pthread_mutex_lock(&s->lock)==EDEADLK);
    sem_t *go=sem_open("/phase14",O_CREAT|O_EXCL,0600,0u);
    CHECK(go!=SEM_FAILED);
    CHECK(sem_open("/phase14",O_CREAT|O_EXCL,0600,1u)==SEM_FAILED && errno==EEXIST);
    sem_t *alias=sem_open("/phase14",O_CREAT,0600,1u);
    CHECK(alias!=SEM_FAILED && sem_trywait(alias)==-1 && errno==EAGAIN);
    CHECK(!sem_close(alias));
    pid_t pid=fork();
    CHECK(pid>=0);
    if (!pid) {
        sem_t *again=sem_open("/phase14",0);
        CHECK(again!=SEM_FAILED && !sem_post(&s->ready));
        CHECK(!sem_wait(again));
        CHECK(pthread_mutex_unlock(&s->lock)==EPERM);
        struct timespec expired={0,0};
        CHECK(pthread_mutex_timedlock(&s->lock,&expired)==ETIMEDOUT);
        CHECK(!sem_post(&s->ready));
        CHECK(!pthread_mutex_lock(&s->lock));
        s->value=42;
        CHECK(!pthread_mutex_unlock(&s->lock));
        CHECK(!sem_close(again));
        _exit(0);
    }
    CHECK(!sem_wait(&s->ready) && !sem_post(go));
    CHECK(!sem_wait(&s->ready) && !pthread_mutex_unlock(&s->lock));
    CHECK(reap(pid) && s->value==42);
    CHECK(!sem_close(go) && !sem_unlink("/phase14"));
    CHECK(!munmap(s,4096) && !shm_unlink("/phase14"));
    puts("shared sync passed");
    int master=posix_openpt(O_RDWR|O_NOCTTY);
    char name[32],ch;
    CHECK(master>=0 && !grantpt(master) && !ptsname_r(master,name,sizeof name));
    CHECK(open(name,O_RDWR)<0 && errno==EACCES);
    CHECK(!unlockpt(master));
    int reader=open(name,O_RDONLY|O_NONBLOCK|O_NOCTTY);
    CHECK(reader>=0 && write(reader,"x",1)==-1 && errno==EBADF);
    int slave=open(name,O_RDWR|O_NOCTTY);
    close(reader);
    CHECK(slave>=0 && write(master,"q",1)==1 && read(slave,&ch,1)==1 && ch=='q');
    close(slave); close(master);
    caught=0;
    pid=forkpty(&master,NULL,NULL,NULL);
    CHECK(pid>=0);
    if (!pid) {
        int tty=open("/dev/tty",O_RDWR);
        CHECK(tty>=0 && tcgetpgrp(tty)==getpid());
        CHECK(signal(SIGWINCH,handler)!=SIG_ERR);
        CHECK(write(tty,"r",1)==1);
        while (!caught) {}
        _exit(caught==SIGWINCH ? 0 : 5);
    }
    CHECK(read(master,&ch,1)==1 && ch=='r');
    struct winsize ws={40,100,0,0};
    CHECK(!ioctl(master,TIOCSWINSZ,&ws) && reap(pid));
    close(master);
    puts("terminal passed");
    int f[2];
    CHECK(signal(SIGPIPE,handler)!=SIG_ERR && !pipe(f));
    close(f[0]);
    CHECK(write(f[1],"x",1)==-1 && errno==EPIPE && caught==SIGPIPE);
    close(f[1]);
    caught=0;
    CHECK(signal(SIGCHLD,handler)!=SIG_ERR);
    pid=fork();
    CHECK(pid>=0);
    if (!pid) _exit(0);
    CHECK(reap(pid));
    for (int i=0;i<1000 && !caught;i++) sched_yield();
    CHECK(caught==SIGCHLD);
    puts("phase14 PASS");
    return 0;
}
