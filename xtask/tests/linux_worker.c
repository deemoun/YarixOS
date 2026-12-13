/* Link directly to the guest glibc. No host Linux sysroot is required. */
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
#endif
static void *worker(void *arg) { return sched_yield() ? 0 : arg; }
#ifdef __x86_64__
__attribute__((force_align_arg_pointer))
#endif
void _start(void) {
    unsigned long tid, mask=0, ts[2]={0};
    unsigned cpu=64;
    void *value=0;
    if (syscall(AFFINITY,0,8,&mask)!=8 || syscall(GETCPU,&cpu,0,0) ||
        cpu>=64 || !(mask & (1UL<<cpu)) || syscall(RESOLUTION,1,ts) || !ts[1]) _exit(3);
    int rc=pthread_create(&tid,0,worker,&mask);
    if (rc) {
        write(1,"worker denied\n",14);
        _exit(rc);
    }
    if (pthread_join(tid,&value) || value!=&mask) _exit(4);
    write(1,"Linux worker PASS\n",18);
    _exit(0);
}
