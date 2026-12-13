#pragma once
#include <sys/types.h>
#define AF_UNIX 1
#define AF_LOCAL AF_UNIX
#define SOCK_STREAM 1
#define SOCK_NONBLOCK 2048
#define SOCK_CLOEXEC 0x80000
#ifdef __cplusplus
extern "C"
#endif
int socketpair(int domain, int type, int protocol, int ends[2]);
