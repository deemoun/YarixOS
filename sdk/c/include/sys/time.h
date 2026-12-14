#pragma once
#include <time.h>
#ifndef __DEFINED_struct_timeval
#define __DEFINED_struct_timeval
struct timeval {
    time_t tv_sec;
    long tv_usec;
};
#endif
#ifdef __cplusplus
extern "C"
#endif
    int gettimeofday(struct timeval *, void *);
#include <sys/select.h>
