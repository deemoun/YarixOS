#include <stddef.h>
#define __DEFINED_sigset_t
#include <signal.h>
#define P_tmpdir "/tmp"
int mkstemps(char *, int);
int napms(int);
char *strcasestr(const char *, const char *);
int strncasecmp(const char *, const char *, __SIZE_TYPE__);
struct sigaction {
    yarix_handler_t sa_handler;
    int sa_flags;
};
static inline int sigaction(int n, const struct sigaction *a, struct sigaction *old) {
    yarix_handler_t h = signal(n, a->sa_handler);
    if (h == SIG_ERR)
        return -1;
    if (old)
        *old = (struct sigaction){h, 0};
    return 0;
}
#define IXON 1024
#define OPOST 1
#define IEXTEN 32768
#define curscr stdscr
int putenv(char *);
#define SYSCONFDIR "/etc"
#define SIGABRT 6
#define SIGSEGV 11
#define SA_RESETHAND 1
