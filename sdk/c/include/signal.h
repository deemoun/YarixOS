#pragma once
#include <stddef.h>
#include <sys/types.h>
#define SIGEV_SIGNAL 0
#define SIGEV_NONE 1
#define SIGEV_THREAD 2
union sigval { int sival_int; void *sival_ptr; };
struct sigevent {
    int sigev_notify, sigev_signo;
    union sigval sigev_value;
    void (*sigev_notify_function)(union sigval);
    void *sigev_notify_attributes;
};
#define SIGHUP 1
#define SIGINT 2
#define SIGQUIT 3
#define SIGALRM 14
#define SIGTTIN 21
#define SIGTTOU 22
#define SIGKILL 9
#define SIGUSR1 10
#define SIGUSR2 12
#define SIGPIPE 13
#define SIGTERM 15
#define SIGCHLD 17
#define SIGTSTP 20
#define SIGWINCH 28
#define SIGCONT 18
#define SIGSTOP 19
#ifdef __cplusplus
extern "C" {
#endif
#include <errno.h>
typedef unsigned int sigset_t;
#define SIG_BLOCK 0
#define SIG_UNBLOCK 1
#define SIG_SETMASK 2
static inline int sigemptyset(sigset_t *set) {
    *set = 0;
    return 0;
}
static inline int sigfillset(sigset_t *set) {
    *set = (1u << SIGQUIT) | (1u << SIGALRM) | (1u << SIGTTIN) | (1u << SIGTTOU) | (1u << 1) | (1u << 2) | (1u << 9) | (1u << 10) | (1u << 12) | (1u << 15) | (1u << 18) | (1u << 19) | (1u << 13) | (1u << 17) | (1u << 20) | (1u << 28);
    return 0;
}
static inline int sigismember(const sigset_t *set, int sig) {
    if (sig != SIGQUIT && sig != SIGALRM && sig != SIGTTIN && sig != SIGTTOU &&
        sig != 1 && sig != 2 && sig != 9 && sig != 10 && sig != 12 && sig != 15 && sig != 18 && sig != 19 && sig != 13 && sig != 17 && sig != 20 && sig != 28) {
        errno = EINVAL;
        return -1;
    }
    return !!(*set & (1u << sig));
}
static inline int sigaddset(sigset_t *set, int sig) {
    if (sigismember(set, sig) < 0)
        return -1;
    *set |= 1u << sig;
    return 0;
}
static inline int sigdelset(sigset_t *set, int sig) {
    if (sigismember(set, sig) < 0)
        return -1;
    *set &= ~(1u << sig);
    return 0;
}
int yarix_sigmask(int, const sigset_t *, sigset_t *);
static inline int pthread_sigmask(int how, const sigset_t *set, sigset_t *old) {
    sigset_t copy = set ? *set : 0;
    return yarix_sigmask(how, set ? &copy : 0, old);
}
static inline int sigprocmask(int how, const sigset_t *set, sigset_t *old) {
    int rc = pthread_sigmask(how, set, old);
    if (rc) {
        errno = rc;
        return -1;
    }
    return 0;
}
typedef int sig_atomic_t;
typedef void (*yarix_handler_t)(int);
#define SIG_DFL ((yarix_handler_t)0)
#define SIG_IGN ((yarix_handler_t)1)
#define SIG_ERR ((yarix_handler_t) - 1)
yarix_handler_t signal(int, yarix_handler_t);
#define SA_NODEFER 1
#define SA_RESETHAND 2
#define SA_RESTART 4
#define SA_ONSTACK 8
#define SS_ONSTACK 1
#define SS_DISABLE 2
#define MINSIGSTKSZ 8192
#define SIGSTKSZ 65536
typedef struct { void *ss_sp; int ss_flags; size_t ss_size; } stack_t;
int sigaltstack(const stack_t *, stack_t *);
struct sigaction { yarix_handler_t sa_handler; sigset_t sa_mask; int sa_flags; };
int sigaction(int, const struct sigaction *, struct sigaction *);
int sigpending(sigset_t *);
int kill(pid_t, int);
int killpg(pid_t, int);
int raise(int);
#ifdef __cplusplus
}
#endif
