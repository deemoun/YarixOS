#include <stdio.h>
#include <stdint.h>
#include <errno.h>
#include <unistd.h>
#include <signal.h>
#include <sys/wait.h>
#define CHECK(x) do { if (!(x)) { fprintf(stderr,"async_signal line %d errno %d\n", __LINE__, errno); return 1; } } while (0)
static volatile sig_atomic_t received;
static unsigned char alt[SIGSTKSZ];
static void handler(int sig) { received = sig; }
static void alt_handler(int sig) {
    volatile char marker;
    uintptr_t sp = (uintptr_t)&marker;
    received = sp >= (uintptr_t)alt && sp < (uintptr_t)(alt + sizeof alt) ? sig : -1;
}

int main(void) {
    int ready[2], status;
    CHECK(!pipe(ready));
    pid_t child = fork();
    CHECK(child >= 0);
    if (!child) {
        close(ready[0]);
        stack_t stack = {alt, 0, sizeof alt};
        struct sigaction action = {alt_handler, 0, SA_ONSTACK};
        CHECK(!sigaltstack(&stack, NULL));
        CHECK(!sigaction(SIGUSR1, &action, NULL));
        CHECK(write(ready[1], "r", 1) == 1);
        while (!received) {}
        _exit(received == SIGUSR1 ? 44 : 45);
    }
    close(ready[1]);
    char c;
    CHECK(read(ready[0], &c, 1) == 1);
    CHECK(!setpgid(child, child) && getpgid(child) == child);
    CHECK(!kill(child, SIGSTOP));
    CHECK(waitpid(child, &status, WUNTRACED) == child);
    CHECK(WIFSTOPPED(status) && WSTOPSIG(status) == SIGSTOP);
    CHECK(waitpid(child, NULL, WNOHANG | WUNTRACED) == 0);
    CHECK(!kill(child, SIGCONT));
    CHECK(waitpid(child, &status, WCONTINUED) == child && WIFCONTINUED(status));
    CHECK(!kill(child, SIGUSR1));
    CHECK(waitpid(child, &status, 0) == child);
    CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 44);
    child = fork();
    CHECK(child >= 0);
    if (!child) {
        CHECK(!raise(SIGSTOP));
        _exit(46);
    }
    CHECK(waitpid(child, &status, WUNTRACED) == child && WIFSTOPPED(status));
    CHECK(!kill(child, SIGCONT));
    CHECK(waitpid(child, &status, 0) == child && WEXITSTATUS(status) == 46);
    sigset_t all;
    CHECK(sigfillset(&all) == 0);
    int extra[] = {SIGQUIT, SIGALRM, SIGTTIN, SIGTTOU};
    for (unsigned i = 0; i < sizeof extra / sizeof extra[0]; ++i) {
        int sig = extra[i];
        CHECK(sigismember(&all, sig) == 1);
        CHECK(signal(sig, handler) != SIG_ERR);
        CHECK(!raise(sig) && received == sig);
    }
    puts("async_signal PASS");
    return 0;
}
