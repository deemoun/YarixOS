#pragma once
#include <stddef.h>
#include <stdint.h>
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
#define SIGILL 4
#define SIGTRAP 5
#define SIGABRT 6
#define SIGBUS 7
#define SIGFPE 8
#define SIGSEGV 11
#define SIGURG 23
#define SIGXCPU 24
#define SIGXFSZ 25
#define SIGVTALRM 26
#define SIGPROF 27
#define SIGPOLL 29
#define SIGIO SIGPOLL
#define SIGPWR 30
#define SIGSYS 31
// Signal-specific si_code values, grouped by signal.
#define ILL_ILLOPC 1
#define ILL_ILLOPN 2
#define ILL_ILLADR 3
#define ILL_ILLTRP 4
#define ILL_PRVOPC 5
#define ILL_PRVREG 6
#define ILL_COPROC 7
#define ILL_BADSTK 8
#define FPE_INTDIV 1
#define FPE_INTOVF 2
#define FPE_FLTDIV 3
#define FPE_FLTOVF 4
#define FPE_FLTUND 5
#define FPE_FLTRES 6
#define FPE_FLTINV 7
#define FPE_FLTSUB 8
#define SEGV_MAPERR 1
#define SEGV_ACCERR 2
#define BUS_ADRALN 1
#define BUS_ADRERR 2
#define BUS_OBJERR 3
#define TRAP_BRKPT 1
#define TRAP_TRACE 2
#define CLD_EXITED 1
#define CLD_KILLED 2
#define CLD_DUMPED 3
#define CLD_TRAPPED 4
#define CLD_STOPPED 5
#define CLD_CONTINUED 6
#define POLL_IN 1
#define POLL_OUT 2
#define POLL_MSG 3
#define POLL_ERR 4
#define POLL_PRI 5
#define POLL_HUP 6
#define SI_MESGQ -3
#define SI_ASYNCIO -4
#define SI_USER 0
#define SI_QUEUE -1
#define SI_TIMER -2
#define SA_SIGINFO 16
typedef struct {
    int si_signo, si_errno, si_code;
    pid_t si_pid;
    uid_t si_uid;
    int si_status;
    union sigval si_value;
    void *si_addr;
    long si_band;
} siginfo_t;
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
    *set = 0xfffefffeu;
    return 0;
}
static inline int sigismember(const sigset_t *set, int sig) {
    if (sig < 1 || sig > 31 || sig == 16) {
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
struct sigaction { union {
    yarix_handler_t sa_handler;
    void (*sa_sigaction)(int, siginfo_t *, void *);
}; sigset_t sa_mask; int sa_flags; };
int sigaction(int, const struct sigaction *, struct sigaction *);
struct timespec;
int sigsuspend(const sigset_t *);
int sigpause(int);
int sigtimedwait(const sigset_t *, siginfo_t *, const struct timespec *);
int sigwaitinfo(const sigset_t *, siginfo_t *);
int sigwait(const sigset_t *, int *);
int sigqueue(pid_t, int, union sigval);
#define SIG_HOLD ((yarix_handler_t)2)
yarix_handler_t sigset(int, yarix_handler_t);
int sighold(int);
int sigrelse(int);
int sigignore(int);
int sigpending(sigset_t *);
int pthread_kill(uintptr_t, int);
int kill(pid_t, int);
int killpg(pid_t, int);
int raise(int);
#ifdef __cplusplus
}
#endif
