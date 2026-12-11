#include <errno.h>
#include <pthread.h>
#include <utime.h>
#include <stdlib.h>

// Optional mpv statistics and watch-later timestamps have no guest equivalent.
int pthread_getcpuclockid(pthread_t t, clockid_t *id) { (void)t; (void)id; return ENOTSUP; }
int utime(const char *path, const struct utimbuf *times) {
    (void)path; (void)times; errno = ENOSYS; return -1;
}

extern int __cxa_atexit(void (*)(void *), void *, void *);
static void invoke(void *fn) { ((void (*)(void))fn)(); }
int atexit(void (*fn)(void)) { return __cxa_atexit(invoke, (void *)fn, NULL); }
