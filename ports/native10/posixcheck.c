#include <pthread.h>
#include <poll.h>
#include <sched.h>
#include <stdlib.h>
#include <semaphore.h>
#include <pty.h>
#include <sys/socket.h>
#include <signal.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/mman.h>
#include <unistd.h>
#include <sys/wait.h>
#include <spawn.h>
#include <string.h>

#define CHECK(expr)                                                                                \
    do {                                                                                           \
        if (!(expr)) {                                                                             \
            fprintf(stderr, "FAIL line %d errno %d: %s\n", __LINE__, errno, #expr);                \
            return 1;                                                                              \
        }                                                                                          \
    } while (0)
static sem_t ready;
static void *producer(void *arg) {
    return sem_post(&ready) ? NULL : arg;
}
static pthread_barrier_t gate;
static pthread_key_t key;
static int destroyed;
static volatile sig_atomic_t caught;
static void handler(int sig) { caught = sig; }
static void destructor(void *value) {
    if (value == &gate)
        destroyed++;
}
static void *worker(void *unused) {
    sigset_t inherited;
    int ok =
        !pthread_sigmask(SIG_SETMASK, NULL, &inherited) && sigismember(&inherited, SIGINT) == 1;
    ok = ok && !pthread_getspecific(key) && !pthread_setspecific(key, &gate);
    for (int i = 0; i < 3; i++)
        pthread_barrier_wait(&gate);
    return ok && pthread_getspecific(key) == &gate ? &gate : NULL;
}
int main(int argc, char **argv) {
    if (argc == 3 && !strcmp(argv[1], "--group")) {
        CHECK(getppid() == atoi(argv[2]) && getpgrp() == getpid());
        CHECK(!setpgid(0, 0));
        return 42;
    }
    if (argc == 2 && !strcmp(argv[1], "--hold")) {
        struct timespec timeout = {10, 0};
        nanosleep(&timeout, NULL);
        return 3;
    }
    if (argc == 2 && !strcmp(argv[1], "--pty")) {
        struct winsize w;
        char input;
        CHECK(isatty(0) && isatty(1) && !ioctl(0, TIOCGWINSZ, &w) && w.ws_col == 91);
        CHECK(read(0, &input, 1) == 1 && input == 'a');
        CHECK(write(1, "b", 1) == 1);
        return 0;
    }
    if (argc == 3 && !strcmp(argv[1], "--verify")) {
        int file = open(argv[2], O_RDONLY);
        char *view = mmap(NULL, 4, PROT_READ, MAP_SHARED, file, 0);
        CHECK(view != MAP_FAILED && view[0] == 'X' && view[1] == 'b');
        CHECK(mprotect(view, 4, 3) == -1 && errno == EACCES);
        CHECK(!close(file) && !munmap(view, 4));
        return 0;
    }
    CHECK(setenv("bad=name", "no", 1) == -1 && errno == EINVAL);
    CHECK(!setenv("PROBE", "ok", 1) && !setenv("PROBE", "no", 0));
    CHECK(!strcmp(getenv("PROBE"), "ok"));
    CHECK(!setenv("SECOND", getenv("PROBE"), 1));
    CHECK(!unsetenv("PROBE") && !getenv("PROBE") && !strcmp(getenv("SECOND"), "ok"));
    CHECK(!setenv("PATH", "/missing:/bin", 1));
    pid_t spawned;
    int code;
    posix_spawnattr_t attr;
    CHECK(getpgrp() > 0 && getpgid(getpid()) == getpgrp());
    CHECK(!posix_spawnattr_init(&attr));
    CHECK(posix_spawnattr_setpgroup(&attr, -1) == EINVAL);
    CHECK(!posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETPGROUP));
    char parent[24];
    snprintf(parent, sizeof parent, "%d", getpid());
    char *probe[] = {argv[0], "--group", parent, NULL};
    CHECK(!posix_spawn(&spawned, argv[0], NULL, &attr, probe, environ));
    struct pollfd exited = {yarix_child_fd(spawned), POLLIN, 0};
    CHECK(exited.fd >= 0 && poll(&exited, 1, 5000) == 1 && (exited.revents & POLLIN));
    CHECK(!close(exited.fd));
    CHECK(waitpid(0, &code, WNOHANG) == -1 && errno == ECHILD);
    CHECK(waitpid(-spawned, &code, 0) == spawned && WEXITSTATUS(code) == 42);
    char *hold[] = {argv[0], "--hold", NULL};
    pid_t member;
    CHECK(!posix_spawn(&spawned, argv[0], NULL, &attr, hold, environ));
    CHECK(!posix_spawnattr_setpgroup(&attr, spawned));
    CHECK(!posix_spawn(&member, argv[0], NULL, &attr, hold, environ));
    CHECK(getpgid(member) == spawned && !kill(-spawned, 0));
    CHECK(!killpg(spawned, SIGTERM));
    for (int i = 0; i < 2; ++i) {
        pid_t done = waitpid(-spawned, &code, 0);
        CHECK((done == spawned || done == member) && WIFSIGNALED(code) && WTERMSIG(code) == SIGTERM);
    }
    CHECK(waitpid(-spawned, NULL, WNOHANG) == -1 && errno == ECHILD);
    CHECK(!posix_spawnattr_destroy(&attr));
    CHECK(!posix_spawn(&spawned, "/bin/true", NULL, NULL, (char *[]){"true", NULL}, environ));
    CHECK(wait(&code) == spawned && code == 0);
    puts("PASS process groups");
    char *cmd[] = {"sh", "-c", "test \"$SECOND\" = ok && exit 37", NULL};
    CHECK(!posix_spawnp(&spawned, "sh", NULL, NULL, cmd, environ));
    CHECK(waitpid(spawned, NULL, 128) == -1 && errno == EINVAL);
    CHECK(waitpid(0, &code, 0) == spawned && WIFEXITED(code) && WEXITSTATUS(code) == 37);
    CHECK(wait(NULL) == -1 && errno == ECHILD);
    puts("PASS PATH search, environment inheritance and wait");
    int master, slave;
    struct winsize size = {.ws_row = 31, .ws_col = 91}, actual;
    CHECK(!openpty(&master, &slave, NULL, NULL, &size));
    CHECK(isatty(master) && isatty(slave));
    CHECK(!ioctl(slave, TIOCGWINSZ, &actual) && actual.ws_row == 31 && actual.ws_col == 91);
    struct termios mode;
    CHECK(!tcgetattr(slave, &mode) && !(mode.c_lflag & ICANON));
    char byte;
    CHECK(write(master, "x", 1) == 1 && read(slave, &byte, 1) == 1 && byte == 'x');
    CHECK(write(slave, "y", 1) == 1 && read(master, &byte, 1) == 1 && byte == 'y');
    posix_spawn_file_actions_t io;
    char *pty_args[] = {argv[0], "--pty", NULL};
    CHECK(!posix_spawn_file_actions_init(&io));
    CHECK(!posix_spawn_file_actions_adddup2(&io, slave, 0));
    CHECK(!posix_spawn_file_actions_adddup2(&io, slave, 1));
    CHECK(!posix_spawn_file_actions_addclose(&io, master));
    CHECK(!posix_spawn_file_actions_addclose(&io, slave));
    CHECK(!posix_spawn(&spawned, argv[0], &io, NULL, pty_args, environ));
    CHECK(!posix_spawn_file_actions_destroy(&io) && !close(slave));
    CHECK(write(master, "a", 1) == 1);
    CHECK(waitpid(spawned, &code, 0) == spawned && code == 0);
    CHECK(read(master, &byte, 1) == 1 && byte == 'b' && !close(master));
    puts("PASS raw PTY and window size");
    int channel[2];
    CHECK(!socketpair(AF_UNIX, SOCK_STREAM, 0, channel));
    CHECK(write(channel[0], "p", 1) == 1 && read(channel[1], &byte, 1) == 1 && byte == 'p');
    CHECK(write(channel[1], "q", 1) == 1 && read(channel[0], &byte, 1) == 1 && byte == 'q');
    CHECK(!close(channel[0]) && !close(channel[1]));
    puts("PASS local socketpair");
    CHECK(sem_init(&ready, 1, 0) == -1 && errno == ENOTSUP);
    CHECK(!sem_init(&ready, 0, SEM_VALUE_MAX));
    CHECK(sem_post(&ready) == -1 && errno == EOVERFLOW);
    CHECK(!sem_destroy(&ready));
    CHECK(!sem_init(&ready, 0, 0));
    struct timespec expired = {0, 0};
    CHECK(sem_timedwait(&ready, &expired) == -1 && errno == ETIMEDOUT);
    CHECK(sem_trywait(&ready) == -1 && errno == EAGAIN);
    pthread_t sender;
    CHECK(!pthread_create(&sender, NULL, producer, &ready));
    CHECK(!sem_wait(&ready));
    void *sent = NULL;
    CHECK(!pthread_join(sender, &sent) && sent == &ready);
    CHECK(!sem_destroy(&ready));
    puts("PASS semaphore handoff");
    char path[80];
    snprintf(path, sizeof path, "/data/.posixcheck-%d", (int)getpid());
    int fd = open(path, O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0 && write(fd, "abcd", 4) == 4);
    int ro = open(path, O_RDONLY);
    CHECK(ro >= 0);
    CHECK(mmap(NULL, 4, 3, MAP_SHARED, ro, 0) == MAP_FAILED && errno == EACCES);
    CHECK(pwrite(fd, "q", 1, 4096) == 1);
    char *entire = mmap(NULL, 4097, 3, MAP_SHARED, fd, 0);
    char *tail = mmap(NULL, 1, PROT_READ, MAP_SHARED, ro, 4096);
    CHECK(entire != MAP_FAILED && tail != MAP_FAILED && tail[0] == 'q');
    entire[4096] = 'z';
    CHECK(tail[0] == 'z' && mprotect(tail, 1, 3) == -1 && errno == EACCES);
    CHECK(!munmap(entire, 4097) && tail[0] == 'z');
    CHECK(!msync(tail, 1, MS_SYNC) && !munmap(tail, 1));
    puts("PASS contained mapping and per-view protection");
    CHECK(!close(ro));
    char *a = mmap(NULL, 4, 3, MAP_SHARED, fd, 0);
    char *b = mmap(NULL, 4, 1, MAP_SHARED, fd, 0);
    CHECK(a != MAP_FAILED && b != MAP_FAILED);
    a[0] = 'X';
    CHECK(b[0] == 'X');
    CHECK(!mprotect(a, 4, PROT_READ));
    CHECK(!msync(a, 4, MS_SYNC));
    pid_t child;
    int status;
    char *args[] = {argv[0], "--verify", path, NULL};
    CHECK(!posix_spawn(&child, argv[0], NULL, NULL, args, environ));
    CHECK(waitpid(child, &status, 0) == child && WIFEXITED(status) && WEXITSTATUS(status) == 0);
    CHECK(!unlink(path));
    puts("PASS second process observed sync");
    char data[4];
    CHECK(pread(fd, data, 4, 0) == 4 && data[0] == 'X');
    CHECK(pwrite(fd, "Y", 1, 1) == 1 && b[1] == 'Y');
    CHECK(!mprotect(a, 4, PROT_NONE));
    CHECK(!mprotect(a, 4, 3));
    CHECK(!close(fd));
    a[2] = 'Z';
    CHECK(!munmap(a, 4) && b[2] == 'Z' && !munmap(b, 4));
    puts("PASS mmap alias, msync, mprotect, descriptor lifetime");
    CHECK(!pthread_key_create(&key, destructor));
    CHECK(!pthread_setspecific(key, &key));
    CHECK(!pthread_barrier_init(&gate, NULL, 2));
    sigset_t blocked;
    CHECK(!sigemptyset(&blocked) && !sigaddset(&blocked, SIGINT));
    CHECK(!pthread_sigmask(SIG_BLOCK, &blocked, NULL));
    pthread_t id;
    CHECK(!pthread_create(&id, NULL, worker, NULL));
    for (int i = 0; i < 3; i++)
        pthread_barrier_wait(&gate);
    void *result = NULL;
    CHECK(!pthread_join(id, &result) && result == &gate && destroyed == 1);
    CHECK(pthread_getspecific(key) == &key);
    CHECK(!pthread_key_delete(key) && !pthread_barrier_destroy(&gate));
    puts("PASS pthread barrier and TLS destruction");
    struct sigaction action = {.sa_handler = handler, .sa_flags = SA_RESETHAND}, prior;
    CHECK(!sigaction(SIGINT, &action, &prior) && prior.sa_handler == SIG_DFL);
    CHECK(!raise(SIGINT) && !raise(SIGINT) && !caught);
    sigset_t pending;
    CHECK(!sigpending(&pending) && sigismember(&pending, SIGINT));
    CHECK(!pthread_sigmask(SIG_UNBLOCK, &blocked, NULL) && caught == SIGINT);
    CHECK(!sigpending(&pending) && !sigismember(&pending, SIGINT));
    CHECK(!sigaction(SIGINT, NULL, &prior) && prior.sa_handler == SIG_DFL);
    CHECK(signal(SIGINT, handler) == SIG_DFL);
    caught = 0;
    CHECK(signal(SIGINT, SIG_IGN) == handler && !raise(SIGINT) && !caught);
    CHECK(signal(SIGINT, SIG_DFL) == SIG_IGN && signal(SIGKILL, handler) == SIG_ERR);
    CHECK(signal(SIGUSR1, handler) == SIG_DFL && !raise(SIGUSR1) && caught == SIGUSR1);
    CHECK(signal(SIGUSR2, handler) == SIG_DFL && !raise(SIGUSR2) && caught == SIGUSR2);
    CHECK(!sched_yield());
    puts("PASS synchronous signal delivery");
    struct timespec t, now;
    CHECK(!clock_gettime(CLOCK_MONOTONIC, &t));
    t.tv_nsec += 2000000;
    if (t.tv_nsec >= 1000000000) {
        t.tv_sec++;
        t.tv_nsec -= 1000000000;
    }
    CHECK(!clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &t, NULL));
    CHECK(!clock_gettime(CLOCK_MONOTONIC, &now));
    CHECK(now.tv_sec > t.tv_sec || (now.tv_sec == t.tv_sec && now.tv_nsec >= t.tv_nsec));
    puts("PASS absolute sleep");
    puts("PARTIAL shared files require msync between processes");
    puts("UNSUPPORTED external signal handlers");
    puts("posixcheck PASS");
    return 0;
}
