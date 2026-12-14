// Restricted per-user System V namespace over shared VM mappings.
#include <sys/shm.h>
#include <sys/stat.h>
#include <sys/mman.h>
key_t ftok(const char *path,int project) {
    struct stat st;
    if (stat(path,&st)) return -1;
    return (key_t)((st.st_ino&65535) | ((st.st_dev&255)<<16) | ((unsigned)project<<24));
}
static void segment_path(char *path,int id) {
    snprintf(path,80,"/data/.sysv-%u-%u",getuid(),(unsigned)id);
}
int shmget(key_t key,size_t size,int flags) {
    if (size>INT64_MAX || (flags & ~(0777|IPC_CREAT|IPC_EXCL))) return time_error(EINVAL);
    char path[80];
    for (unsigned attempt=0;attempt<16;attempt++) {
        int id=key&INT_MAX;
        if (key==IPC_PRIVATE) {
            if (yarix_entropy((unsigned char *)&id,sizeof id)!=sizeof id) return time_error(EIO);
            id &= INT_MAX;
        }
        segment_path(path,id);
        int fd=-1;
        if (key==IPC_PRIVATE || (flags&IPC_CREAT)) {
            fd=open(path,O_CREAT|O_EXCL|O_RDWR|O_CLOEXEC,flags&0777);
            if (fd>=0) {
                int rc=size ? ftruncate(fd,size) : time_error(EINVAL);
                int saved=errno;
                close(fd);
                if (rc) { unlink(path); return time_error(saved); }
                return id;
            }
            if (errno!=EEXIST) return -1;
            if (key==IPC_PRIVATE) continue;
            if (flags&IPC_EXCL) return -1;
        }
        struct stat st;
        if (stat(path,&st)) return -1;
        if ((size_t)st.st_size<size) return time_error(EINVAL);
        return id;
    }
    return time_error(EAGAIN);
}
int shmctl(int id,int op,struct shmid_ds *out) {
    char path[80];
    segment_path(path,id);
    if (op==IPC_RMID) return unlink(path);
    if (op==IPC_SET) return time_error(ENOTSUP);
    if (op!=IPC_STAT || !out) return time_error(EINVAL);
    struct stat st;
    if (stat(path,&st)) return -1;
    *out=(struct shmid_ds){.shm_segsz=st.st_size,
        .shm_perm={getuid(),getuid(),getgid(),getgid(),st.st_mode&0777}};
    return 0;
}
static pthread_mutex_t segment_lock=PTHREAD_MUTEX_INITIALIZER;
static struct { void *addr; size_t size; } attachments[64];
void *shmat(int id,const void *addr,int flags) {
    if (addr || flags&~SHM_RDONLY) { errno=EINVAL; return MAP_FAILED; }
    char path[80];
    segment_path(path,id);
    int ro=flags&SHM_RDONLY;
    int fd=open(path,(ro ? O_RDONLY : O_RDWR)|O_CLOEXEC);
    if (fd<0) return MAP_FAILED;
    struct stat st;
    void *p=MAP_FAILED;
    if (!fstat(fd,&st)) p=mmap(NULL,st.st_size,PROT_READ|(ro ? 0 : PROT_WRITE),MAP_SHARED,fd,0);
    int saved=errno;
    close(fd);
    if (p==MAP_FAILED) { errno=saved; return p; }
    pthread_mutex_lock(&segment_lock);
    for (int i=0;i<64;i++) if (!attachments[i].addr) {
        attachments[i].addr=p;
        attachments[i].size=st.st_size;
        pthread_mutex_unlock(&segment_lock);
        return p;
    }
    pthread_mutex_unlock(&segment_lock);
    munmap(p,st.st_size);
    errno=EMFILE;
    return MAP_FAILED;
}
int shmdt(const void *addr) {
    pthread_mutex_lock(&segment_lock);
    for (int i=0;i<64;i++) if (addr && attachments[i].addr==addr) {
        int rc=munmap(attachments[i].addr,attachments[i].size);
        if (!rc) attachments[i].addr=NULL;
        pthread_mutex_unlock(&segment_lock);
        return rc;
    }
    pthread_mutex_unlock(&segment_lock);
    return time_error(EINVAL);
}

int posix_madvise(void *ptr, size_t length, int advice) {
    int saved=errno;
    // POSIX DONTNEED is advisory and must preserve the contents.
    if (advice==POSIX_MADV_DONTNEED) advice=MADV_NORMAL;
    int rc=madvise(ptr,length,advice) ? errno : 0;
    errno=saved;
    return rc;
}
