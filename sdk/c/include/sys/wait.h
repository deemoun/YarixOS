#pragma once
#include <sys/types.h>
#define WNOHANG 1
#define WIFEXITED(s) (((s) & 127) == 0)
#define WEXITSTATUS(s) (((s) >> 8) & 255)
#ifdef __cplusplus
extern "C" {
#endif
int yarix_child_fd(pid_t);
pid_t waitpid(pid_t, int *, int);
#ifdef __cplusplus
}
#endif
