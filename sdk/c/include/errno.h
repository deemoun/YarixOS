#pragma once
#define EPERM 1
#define EILSEQ 84
#define ENOENT 2
#define EIO 5
#define ENXIO 6
#define EBADF 9
#define EAGAIN 11
#define ENOMEM 12
#define EACCES 13
#define EFAULT 14
#define EBUSY 16
#define EEXIST 17
#define ENOTDIR 20
#define EISDIR 21
#define EINVAL 22
#define EMFILE 24
#define ENOSPC 28
#define ESPIPE 29
#define EROFS 30
#define EPIPE 32
#define ENAMETOOLONG 36
#define EOVERFLOW 75
#ifdef __cplusplus
extern "C" {
#endif
int *__yarix_errno(void);
#ifdef __cplusplus
}
#endif
#define errno (*__yarix_errno())
#define EXDEV 18
#define ERANGE 34
#define ENOTEMPTY 39
#define EINTR 4
#define E2BIG 7
#define ENOEXEC 8
#define ECHILD 10
#define ENOTTY 25
#define ENOTSUP 95
#define ESHUTDOWN 108
#define ESRCH 3
#define EDEADLK 35
#define ETIMEDOUT 110

#define EADDRINUSE 98
#define ECONNREFUSED 111
#define EWOULDBLOCK EAGAIN
#define ENOSYS 38
#define ELOOP 40
#define EMSGSIZE 90
#define EINPROGRESS 115
#define ECANCELED 125
#define EALREADY 114
#define EADDRNOTAVAIL 99
#define ENETDOWN 100
#define ENETUNREACH 101
#define ECONNABORTED 103
#define ECONNRESET 104
#define ENOBUFS 105
#define EISCONN 106
#define ENOTCONN 107
#define EHOSTUNREACH 113
