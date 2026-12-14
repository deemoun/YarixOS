#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdio.h>
#include <stdint.h>
#include <string.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <semaphore.h>
#include <unistd.h>
#define CHECK(x) do { if (!(x)) { fprintf(stderr,"vm_link line %d errno %d\n",__LINE__,errno); return 1; } } while (0)
static _Thread_local int value=19;
static _Thread_local _Alignas(128) char buffer[17];
static void *worker(void *ptr) {
    if (value!=19 || buffer[0] || ((uintptr_t)buffer%128)) return NULL;
    value=42;
    buffer[0]='x';
    return ptr;
}
extern int __cxa_atexit(void (*)(void *),void *,void *);
extern void __cxa_finalize(void *);
static int order;
static void note(void *p) { order=order*10+*(int *)p; }
int main(void) {
    char dst[5]="abc", fields[]="a,,b", *next=fields, *formatted=NULL;
    CHECK(strlcat(dst,"def",sizeof dst)==6 && !strcmp(dst,"abcd"));
    CHECK(!strcmp(strsep(&next,","),"a") && !*strsep(&next,",") && !strcmp(next,"b"));
    CHECK(asprintf(&formatted,"%s-%d",dst,17)==7 && !strcmp(formatted,"abcd-17"));
    free(formatted);
    int fd=open("/data/overlap",O_RDWR|O_CREAT|O_TRUNC,0600);
    CHECK(fd>=0 && !ftruncate(fd,12288));
    CHECK(pwrite(fd,"Z",1,8191)==1);
    int ro=open("/data/overlap",O_RDONLY);
    volatile char *readonly=mmap(NULL,8192,PROT_READ,MAP_SHARED,ro,4096);
    CHECK(readonly!=MAP_FAILED && !close(ro));
    CHECK(pwrite(fd,"r",1,4097)==1 && readonly[1]=='r');
    volatile char *a=mmap(NULL,8192,3,MAP_SHARED,fd,0);
    volatile char *b=mmap(NULL,8192,3,MAP_SHARED,fd,4096);
    CHECK(a!=MAP_FAILED && b!=MAP_FAILED && b[4095]=='Z');
    a[4100]='a';
    CHECK(b[4]=='a' && readonly[4]=='a');
    CHECK(mprotect((void *)readonly,8192,3)==-1 && errno==EACCES);
    CHECK(!munmap((void *)readonly,8192));
    sem_t *ready=(sem_t *)(a+4096+64);
    sem_t *alias=(sem_t *)(b+64);
    CHECK(!sem_init(ready,1,0));
    pid_t child=fork();
    CHECK(child>=0);
    if (!child) {
        b[7]='f';
        _exit(sem_post(alias)!=0);
    }
    CHECK(!sem_wait(ready) && a[4103]=='f');
    int status;
    CHECK(waitpid(child,&status,0)==child && status==0 && !sem_destroy(ready));
    b[4095]='b';
    CHECK(a[8191]=='b' && !msync((void *)b,8192,MS_SYNC));
    CHECK(!munmap((void *)a,8192));
    b[4096]='c';
    CHECK(!munmap((void *)b,8192));
    char c;
    CHECK(pread(fd,&c,1,4100)==1 && c=='a');
    CHECK(pread(fd,&c,1,8191)==1 && c=='b');
    CHECK(pread(fd,&c,1,8192)==1 && c=='c');
    close(fd);
    unlink("/data/overlap");
    char *p=mmap(NULL,12288,3,MAP_PRIVATE|MAP_ANON,-1,0);
    CHECK(p!=MAP_FAILED && !madvise(p,12288,MADV_WILLNEED));
    p[0]=1; p[4096]=2; p[8192]=3;
    CHECK(!mlock(p+4100,1));
    CHECK(madvise(p+4096,4096,MADV_DONTNEED)==-1 && errno==EINVAL);
    child=fork();
    CHECK(child>=0);
    if (!child) _exit(madvise(p+4096,4096,MADV_DONTNEED) || p[4096]);
    CHECK(waitpid(child,&status,0)==child && status==0 && p[4096]==2);
    CHECK(!munlock(p+4096,4096) && !madvise(p+4096,4096,MADV_DONTNEED));
    CHECK(p[0]==1 && !p[4096] && p[8192]==3);
    CHECK(!mprotect(p+4096,4096,PROT_NONE) && !mprotect(p+4096,4096,3));
    p[4096]=4;
    CHECK(!munmap(p,12288));
    void *ptr=NULL;
    CHECK(posix_memalign(&ptr,3,10)==EINVAL && !ptr);
    CHECK(!posix_memalign(&ptr,128,17) && !((uintptr_t)ptr%128));
    free(ptr);
    pthread_t t;
    value=100; buffer[0]='y';
    CHECK(!pthread_create(&t,NULL,worker,&t) && !pthread_join(t,&ptr));
    CHECK(ptr==&t && value==100 && buffer[0]=='y');
    int first=1, second=2;
    CHECK(!__cxa_atexit(note,&first,&first) && !__cxa_atexit(note,&second,&first));
    CHECK(!__cxa_atexit(note,&first,&second));
    __cxa_finalize(&first);
    __cxa_finalize(&first);
    CHECK(order==21);
    __cxa_finalize(&second);
    CHECK(order==211);
    void *main=dlopen(NULL,RTLD_NOW);
    CHECK(main && !dlsym(main,"absent") && dlerror() && !dlerror());
    CHECK(!dlclose(main) && dlclose(main)==-1);
    puts("vm_link PASS");
    return 0;
}
