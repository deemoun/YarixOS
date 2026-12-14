#pragma once
#include <sys/types.h>
typedef int key_t;
#define IPC_PRIVATE 0
#define IPC_CREAT 01000
#define IPC_EXCL 02000
#define IPC_RMID 0
#define IPC_SET 1
#define IPC_STAT 2
struct ipc_perm { uid_t uid, cuid; gid_t gid, cgid; mode_t mode; };
#ifdef __cplusplus
extern "C" {
#endif
key_t ftok(const char *, int);
#ifdef __cplusplus
}
#endif
