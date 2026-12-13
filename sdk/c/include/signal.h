#pragma once
#include <sys/types.h>
#define SIGHUP 1
#define SIGINT 2
#define SIGKILL 9
#define SIGTERM 15
#ifdef __cplusplus
extern "C" {
#endif
int kill(pid_t, int);
int raise(int);
#ifdef __cplusplus
}
#endif
