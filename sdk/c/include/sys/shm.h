#pragma once
#include <stddef.h>
#include <sys/ipc.h>
#define SHM_RDONLY 010000
struct shmid_ds { struct ipc_perm shm_perm; size_t shm_segsz; };
#ifdef __cplusplus
extern "C" {
#endif
int shmget(key_t,size_t,int);
void *shmat(int,const void *,int);
int shmdt(const void *);
int shmctl(int,int,struct shmid_ds *);
#ifdef __cplusplus
}
#endif
