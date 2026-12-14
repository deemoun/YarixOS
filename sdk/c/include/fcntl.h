#pragma once
#include <sys/types.h>
#define O_RDONLY 0
#define O_WRONLY 1
#define O_RDWR 2
#define O_CREAT 64
#define O_EXCL 128
#define O_NOCTTY 256
#define O_TRUNC 512
#define O_APPEND 1024
#define O_DIRECTORY 0x10000
#define O_NONBLOCK 2048
#define O_LARGEFILE 0
#define F_DUPFD 0
#define F_GETFL 3
#define F_SETFL 4
#define F_DUPFD_CLOEXEC 1030
#ifdef __cplusplus
extern "C" {
#endif
int open(const char *path, int flags, ...);
#define O_CLOEXEC 0x80000
#define F_GETFD 1
#define F_SETFD 2
#define FD_CLOEXEC 1
int fcntl(int fd, int command, ...);
#ifdef __cplusplus
}
#endif
#define O_SYNC 0x101000
#define O_DSYNC 0x1000
