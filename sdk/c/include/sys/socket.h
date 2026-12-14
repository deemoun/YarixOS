#pragma once
#include <sys/types.h>
#define AF_UNIX 1
#define AF_LOCAL AF_UNIX
#define SOCK_STREAM 1
#define SOCK_NONBLOCK 2048
#define SOCK_CLOEXEC 0x80000
typedef unsigned int socklen_t;
typedef unsigned short sa_family_t;
struct sockaddr_storage { sa_family_t ss_family; unsigned char padding[118]; unsigned long alignment; };
struct sockaddr {
    sa_family_t sa_family;
    char sa_data[14];
};
#ifdef __cplusplus
extern "C" {
#endif
int socketpair(int domain, int type, int protocol, int ends[2]);
int socket(int, int, int);
int bind(int, const struct sockaddr *, socklen_t);
int connect(int, const struct sockaddr *, socklen_t);
int listen(int, int);
int accept(int, struct sockaddr *, socklen_t *);
int accept4(int, struct sockaddr *, socklen_t *, int);
#ifdef __cplusplus
}
#endif
