#pragma once
#ifdef __cplusplus
extern "C" {
#endif
#include "../../../sdk/c/include/unistd.h"
#ifdef __cplusplus
}
#endif
#define F_OK 0
#define _POSIX_MONOTONIC_CLOCK 200809L
#ifdef __cplusplus
extern "C" {
#endif
int ftruncate(int, off_t);
int access(const char *, int);
#ifdef __cplusplus
}
#endif
