#pragma once
#include <sys/types.h>
#define WNOHANG 1
#define WIFEXITED(s) (((s) & 127) == 0)
#define WEXITSTATUS(s) (((s) >> 8) & 255)
pid_t waitpid(pid_t, int *, int);
