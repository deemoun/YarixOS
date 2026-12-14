#include <stdio.h>
#include <errno.h>
#include <unistd.h>
#include <signal.h>
#include <fcntl.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>

#define CHECK(x) do { if (!(x)) { fprintf(stderr,"fork_exec line %d errno %d\n", __LINE__, errno); return 1; } } while (0)
static volatile int data = 17;
int main(int argc, char **argv) {
    if (argc == 3) {
        int status;
        pid_t child = atoi(argv[1]);
        CHECK(waitpid(child, &status, 0) == child && WEXITSTATUS(status) == 31);
        CHECK(fcntl(atoi(argv[2]), F_GETFD) == -1 && errno == EBADF);
        sigset_t mask;
        CHECK(!sigprocmask(SIG_SETMASK, NULL, &mask) && sigismember(&mask, SIGUSR2));
        CHECK(signal(SIGUSR1, SIG_DFL) == SIG_IGN);
        puts("fork_exec PASS");
        return 0;
    }
    if (argc == 4) {
        CHECK(getpid() == atoi(argv[1]) && getppid() == atoi(argv[2]));
        CHECK(getenv("TEST") && !strcmp(getenv("TEST"), "passed"));
        CHECK(data == 17 && write(atoi(argv[3]), "e", 1) == 1);
        return 43;
    }
    int f[2], status;
    CHECK(!pipe(f));
    pid_t parent = getpid();
    pid_t child = fork();
    CHECK(child >= 0);
    if (!child) {
        CHECK(getpid() != parent && getppid() == parent);
        data = 23;
        char pid[20], ppid[20], fd[20];
        snprintf(pid, sizeof pid, "%d", getpid());
        snprintf(ppid, sizeof ppid, "%d", parent);
        snprintf(fd, sizeof fd, "%d", f[1]);
        char *args[] = {argv[0], pid, ppid, fd, NULL};
        char *env[] = {"TEST=passed", NULL};
        CHECK(execve("/no-such-executable", args, env) == -1 && errno == ENOENT);
        CHECK(data == 23 && write(f[1], "f", 1) == 1);
        execve(argv[0], args, env);
        perror("execve");
        _exit(99);
    }
    close(f[1]);
    CHECK(waitpid(child, &status, 0) == child);
    CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 43 && data == 17);
    char c;
    CHECK(read(f[0], &c, 1) == 1 && c == 'f');
    CHECK(read(f[0], &c, 1) == 1 && c == 'e');
    CHECK(waitpid(child, NULL, WNOHANG) == -1 && errno == ECHILD);
    CHECK(!fcntl(f[0], F_SETFD, FD_CLOEXEC));
    for (int i = 0; i < 10; ++i) {
        data = i;
        child = fork();
        CHECK(child >= 0);
        if (!child) {
            CHECK(data == i);
            data = 98;
            _exit(30);
        }
        CHECK(waitpid(child, &status, 0) == child && WEXITSTATUS(status) == 30);
        CHECK(data == i);
    }
    child = fork();
    CHECK(child >= 0);
    if (!child) _exit(31);
    char id[20], fd[20];
    snprintf(id, sizeof id, "%d", child);
    snprintf(fd, sizeof fd, "%d", f[0]);
    CHECK(!setenv("PATH", "/missing:/data", 1));
    CHECK(signal(SIGUSR1, SIG_IGN) != SIG_ERR);
    sigset_t mask;
    sigemptyset(&mask);
    sigaddset(&mask, SIGUSR2);
    CHECK(!sigprocmask(SIG_BLOCK, &mask, NULL));
    char *args[] = {argv[0], id, fd, NULL};
    execvp("fork_exec", args);
    perror("execvp");
    return 1;
}
