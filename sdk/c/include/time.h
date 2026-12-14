#pragma once
struct tm;
typedef long time_t;
typedef long clock_t;
typedef int clockid_t;
#include <sys/yarix_timespec.h>
#define CLOCK_REALTIME 0
#define CLOCK_MONOTONIC 1
#ifdef __cplusplus
extern "C" {
#endif
int clock_gettime(clockid_t, struct timespec *);
int nanosleep(const struct timespec *, struct timespec *);
#define TIMER_ABSTIME 1
int clock_nanosleep(clockid_t, int, const struct timespec *, struct timespec *);
time_t time(time_t *);
clock_t clock(void);
#ifdef __cplusplus
}
#endif
