#pragma once
#include <sys/time.h>
#define FD_SETSIZE 128
typedef struct {
    unsigned long bits[2];
} fd_set;
static inline void FD_ZERO(fd_set *s) { s->bits[0] = s->bits[1] = 0; }
static inline void FD_SET(int f, fd_set *s) { s->bits[f / 64] |= 1UL << (f % 64); }
static inline void FD_CLR(int f, fd_set *s) { s->bits[f / 64] &= ~(1UL << (f % 64)); }
static inline int FD_ISSET(int f, const fd_set *s) {
    return !!(s->bits[f / 64] & (1UL << (f % 64)));
}
#ifdef __cplusplus
extern "C"
#endif
    int select(int, fd_set *, fd_set *, fd_set *, struct timeval *);
