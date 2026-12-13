#include <signal.h>
#include <spawn.h>
#include <sys/wait.h>
#include <pthread.h>
#include <sys/socket.h>
#include <unistd.h>
#include <stdio.h>
#include <fcntl.h>
static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t cond = PTHREAD_COND_INITIALIZER;
static pthread_once_t once = PTHREAD_ONCE_INIT;
static pthread_key_t key;
static int ready, initialized;
static void init(void) { ++initialized; }
static void *worker(void *arg) {
    pthread_once(&once,init);
    pthread_setspecific(key,arg);
    pthread_mutex_lock(&mutex);
    ready=1;
    pthread_cond_signal(&cond);
    pthread_mutex_unlock(&mutex);
    return pthread_getspecific(key);
}
int main(int argc, char **argv) {
    if (argc == 2) { raise(SIGTERM); return 8; }
    char *child[] = {argv[0], "exit", NULL};
    pid_t pid;
    int status;
    if (posix_spawn(&pid, argv[0], NULL, NULL, child, environ) ||
        waitpid(pid, &status, 0) != pid || !WIFSIGNALED(status) || WTERMSIG(status) != SIGTERM) return 9;
    pthread_t tid;
    if (kill(getpid(),0) || raise(0) || kill(-1,SIGTERM)!=-1 || errno!=EINVAL) return 7;
    void *answer=NULL;
    struct timespec now;
    if (clock_gettime(CLOCK_MONOTONIC,&now) || pthread_key_create(&key,NULL)) return 1;
    pthread_mutex_lock(&mutex);
    if (pthread_create(&tid,NULL,worker,&ready)) return 2;
    pthread_once(&once,init);
    while (!ready) pthread_cond_wait(&cond,&mutex);
    pthread_mutex_unlock(&mutex);
    if (pthread_join(tid,&answer) || answer!=&ready || initialized!=1 || pthread_getspecific(key)) return 3;
    pthread_key_delete(key);
    int fd[2];
    char ch;
    if (pipe2(fd,O_NONBLOCK|O_CLOEXEC) || read(fd[0],&ch,1)!=-1 || errno!=EAGAIN) return 4;
    close(fd[0]); close(fd[1]);
    if (socketpair(AF_UNIX,SOCK_STREAM,0,fd)) return 5;
    for (int i=0;i<2;i++)
        if (write(fd[i],"Z",1)!=1 || read(fd[1-i],&ch,1)!=1 || ch!='Z') return 6;
    close(fd[0]); close(fd[1]);
    printf("POSIX PASS uid=%u pid=%d\n",getuid(),getpid());
    return 0;
}
