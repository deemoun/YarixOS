/* Link directly to the guest glibc. No host Linux sysroot is required. */
extern int open(const char *, int, ...);
extern int close(int);
extern int pthread_create(unsigned long *, const void *, void *(*)(void *), void *);
extern int pthread_join(unsigned long, void **);
extern long write(int, const void *, unsigned long);
extern int sched_yield(void);
extern long syscall(long,...);
extern void _exit(int);
#ifdef __aarch64__
#define AFFINITY 123
#define GETCPU 168
#define RESOLUTION 114
#else
#define AFFINITY 204
#define GETCPU 309
#define RESOLUTION 229

// Two private aliases initially read the same immutable system-image page.
// The first write after a protection change must remain local to one alias.
extern void *mmap(void *, unsigned long, int, int, int, long);
extern int mprotect(void *, unsigned long, int);
extern int munmap(void *, unsigned long);
static void image_pages(void) {
    enum { READ = 1, WRITE = 2, PRIVATE = 2, PAGE = 4096 };
    int fd = open("/linux/lib/libc.so.6", 0);
    if (fd < 0) _exit(5);
    unsigned char *first = mmap(0, PAGE, READ, PRIVATE, fd, 0);
    unsigned char *second = mmap(0, PAGE, READ, PRIVATE, fd, 0);
    if (first == (void *)-1 || second == (void *)-1 || first[0] != 0x7f ||
        second[0] != 0x7f) _exit(6);
    if (mprotect(first, PAGE, 0) || mprotect(first, PAGE, READ | WRITE)) _exit(7);
    first[0] = 0;
    if (first[0] != 0 || second[0] != 0x7f) _exit(8);
    volatile unsigned char *zero = mmap(0, 4 * PAGE, READ | WRITE, PRIVATE | 32, -1, 0);
    if (zero == (void *)-1 || zero[0] || zero[PAGE]) _exit(17);
    zero[0] = 42;
    if (zero[PAGE] || zero[0] != 42) _exit(18);
    if (syscall(RESOLUTION, 1, zero + 2 * PAGE) ||
        !((volatile unsigned long *)(zero + 2 * PAGE))[1]) _exit(19);
    if (munmap((void *)zero, 4 * PAGE)) _exit(20);
    if (munmap(first, PAGE) || munmap(second, PAGE) || close(fd)) _exit(9);
}
#endif
#ifdef __aarch64__
#define MASK 135
#define ACTION 134
#define CLONE 220
#else
#define MASK 14
#define ACTION 13
#define CLONE 56
#endif

extern int waitpid(int, int *, int);
extern int kill(int, int);
extern int getpid(void);
extern int getppid(void);
extern int execve(const char *, char *const *, char *const *);
extern int posix_openpt(int);
extern int unlockpt(int);
extern int ptsname_r(int, char *, unsigned long);
extern int setsid(void);
extern long read(int, void *, unsigned long);
extern int ioctl(int, unsigned long, ...);
static void terminal_checks(void) {
    int master = posix_openpt(2 | 256);
    char path[64], byte;
    if (master < 0 || ptsname_r(master, path, sizeof path)) _exit(30);
    if (open(path, 2) >= 0 || unlockpt(master)) _exit(31);
    int pid = syscall(CLONE, 17, 0, 0, 0, 0), status;
    if (!pid) {
        close(master);
        if (setsid() != getpid()) _exit(32);
        int slave = open(path, 2);
        if (slave < 0 || ioctl(slave, 0x540e, 0)) _exit(33);
        if (write(slave, "p", 1) != 1) _exit(34);
        _exit(0);
    }
    if (pid < 0 || waitpid(pid, &status, 0) != pid) _exit(35);
    if (status) _exit(status >> 8 ? status >> 8 : 36);
    if (read(master, &byte, 1) != 1 || byte != 'p') _exit(37);
    close(master);
}
static void process_checks(void) {
    terminal_checks();
    unsigned long ignored[4] = {1, 0, 0, 0};
    if (syscall(ACTION, 9, ignored, 0, 8) != -1 ||
        syscall(ACTION, 19, ignored, 0, 8) != -1 ||
        syscall(MASK, 2, 0, 0, 4) != -1) _exit(10);
    int parent = getpid(), status = 0;
    long child = syscall(CLONE, 17, 0, 0, 0, 0);
    if (!child) {
        if (getppid() != parent) _exit(11);
        char *args[] = {"sh", "-c", "exit 23", 0};
        char *env[] = {"PATH=/linux/bin", 0};
        execve("/linux/bin/sh", args, env);
        _exit(12);
    }
    if (child < 0 || waitpid(child, &status, 0) != child || status != (23 << 8)) _exit(13);
    child = syscall(CLONE, 17, 0, 0, 0, 0);
    if (!child) {
        for (int i = 0; i < 100000; ++i) sched_yield();
        _exit(14);
    }
    if (child < 0 || waitpid(child, &status, 1) || kill(child, 9) ||
        waitpid(child, &status, 0) != child || status != 9) _exit(15);
    write(1, "Linux process PASS\n", 19);
}
static void *worker(void *arg) {
    unsigned long bits = 0;
    if (syscall(MASK, 2, 0, &bits, 8) || !(bits & 2) || (bits & 0x40100)) return 0;
    return sched_yield() ? 0 : arg;
}
#ifdef __x86_64__
__attribute__((force_align_arg_pointer))
#endif
void _start(void) {
    unsigned long tid, mask=0, ts[2]={0};
    unsigned cpu=64;
    void *value=0;
    if (syscall(AFFINITY,0,8,&mask)!=8 || syscall(GETCPU,&cpu,0,0) ||
        cpu>=64 || !(mask & (1UL<<cpu)) || syscall(RESOLUTION,1,ts) || !ts[1]) _exit(3);
#ifdef __x86_64__
    image_pages();
#endif
    unsigned long blocked = 0x40102;
    if (syscall(MASK, 2, &blocked, 0, 8)) _exit(16);
    int rc=pthread_create(&tid,0,worker,&mask);
    if (rc) {
        write(1,"worker denied\n",14);
        _exit(rc);
    }
    if (pthread_join(tid,&value) || value!=&mask) _exit(4);
#ifdef PROCESS_CHECKS
    process_checks();
#endif
    write(1,"Linux worker PASS\n",18);
    _exit(0);
}
