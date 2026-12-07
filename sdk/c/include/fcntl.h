#pragma once
#include <sys/types.h>
#define O_RDONLY 0
#define O_WRONLY 1
#define O_RDWR 2
#define O_CREAT 64
#define O_EXCL 128
#define O_TRUNC 512
#define O_APPEND 1024
int open(const char *path, int flags, ...);
#define O_CLOEXEC 0x80000
#define F_GETFD 1
#define F_SETFD 2
#define FD_CLOEXEC 1
int fcntl(int fd, int command, ...);
