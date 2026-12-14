#pragma once
struct tm;
typedef long time_t;
typedef long clock_t;
typedef int clockid_t;
#include <sys/yarix_timespec.h>
#define CLOCK_REALTIME 0
#define CLOCK_MONOTONIC 1
#define CLOCK_PROCESS_CPUTIME_ID 2
#define CLOCK_THREAD_CPUTIME_ID 3
#define CLOCKS_PER_SEC 1000000L
typedef int timer_t;
struct sigevent;
struct itimerspec { struct timespec it_interval, it_value; };
#ifdef __cplusplus
extern "C" {
#endif
int timer_create(clockid_t, struct sigevent *, timer_t *);
int timer_delete(timer_t);
int timer_gettime(timer_t, struct itimerspec *);
int timer_settime(timer_t, int, const struct itimerspec *, struct itimerspec *);
int timer_getoverrun(timer_t);
int clock_getres(clockid_t, struct timespec *);
int clock_gettime(clockid_t, struct timespec *);
int nanosleep(const struct timespec *, struct timespec *);
#define TIMER_ABSTIME 1
int clock_nanosleep(clockid_t, int, const struct timespec *, struct timespec *);
time_t time(time_t *);
clock_t clock(void);
#ifdef __cplusplus
}
#endif
