/* Linux ABI, LP64. Translate S-Lang and MC select calls to the event-driven
 * LinuxRun poll implementation. Never pass guest libc pointers to host code. */
typedef unsigned long Set;
struct Time {
    long sec, usec;
};
struct Poll {
    int fd;
    short events, revents;
};
extern int poll(struct Poll *, unsigned long, int);
extern int *__errno_location(void);
static int fail(int e) {
    *__errno_location() = e;
    return -1;
}
static int has(Set *p, int i) { return p && ((p[i / 64] >> (i % 64)) & 1); }
static void set(Set *p, int i) { p[i / 64] |= 1UL << (i % 64); }
struct Timespec { long sec, nsec; };
extern int ppoll(struct Poll *, unsigned long, const struct Timespec *, const void *);
static int wait_sets(int n, Set *r, Set *w, Set *x, struct Time *t,
                     const struct Timespec *ts, const void *mask, int precise) {
    if (n < 0 || n > 1024)
        return fail(22);
    int timeout = -1;
    if (t) {
        if (t->sec < 0 || t->sec > 2147482 || t->usec < 0 || t->usec >= 1000000)
            return fail(22);
        timeout = t->sec * 1000 + (t->usec + 999) / 1000;
    }
    struct Poll f[1024];
    int count = 0;
    for (int i = 0; i < n; i++) {
        int m = has(r, i) | (has(w, i) << 2) | (has(x, i) << 1);
        if (m)
            f[count++] = (struct Poll){i, m, 0};
    }
    if ((precise ? ppoll(f, count, ts, mask) : poll(f, count, timeout)) < 0)
        return -1;
    for (int i = 0; i < count; i++)
        if (f[i].revents & 32)
            return fail(9);
    for (int i = 0; i < (n + 63) / 64; i++) {
        if (r)
            r[i] = 0;
        if (w)
            w[i] = 0;
        if (x)
            x[i] = 0;
    }
    int bits = 0;
    for (int j = 0; j < count; j++) {
        int i = f[j].fd, m = f[j].events, e = f[j].revents;
        if ((m & 1) && (e & 25)) {
            set(r, i);
            bits++;
        }
        if ((m & 4) && (e & 12)) {
            set(w, i);
            bits++;
        }
        if ((m & 2) && (e & 2)) {
            set(x, i);
            bits++;
        }
    }
    return bits;
}

int select(int n, Set *r, Set *w, Set *x, struct Time *t) {
    return wait_sets(n, r, w, x, t, 0, 0, 0);
}

/* Readline waits through pselect even when no timeout is set. */
int pselect(int n, Set *r, Set *w, Set *x, const struct Timespec *ts, const void *mask) {
    if (ts && (ts->sec < 0 || ts->nsec < 0 || ts->nsec >= 1000000000))
        return fail(22);
    return wait_sets(n, r, w, x, 0, ts, mask, 1);
}

/* A single-threaded caller sending an unblocked signal to itself must run
 * the handler before kill returns. libevent uses this to wake its own loop.
 * Leave default dispositions and extended signal frames to LinuxRun. */
extern int getpid(void);
extern long syscall(long, ...);
#ifdef __aarch64__
enum { SendSignal = 129, Action = 134, Mask = 135 };
#else
enum { SendSignal = 62, Action = 13, Mask = 14 };
#endif
int kill(int pid, int sig) {
    if (sig > 0 && sig <= 64 && pid == getpid() && sig != 9 && sig != 19 && sig != 18) {
        struct { Set handler, flags, restorer, mask; } sa;
        Set old, bit = 1UL << (sig - 1);
        if (!syscall(Action, sig, 0L, &sa, 8L)) {
            if (sa.handler == 1)
                return 0;
            if (sa.handler > 1 && !(sa.flags & (4UL | 0x80000000UL))) {
                Set block = sa.mask | ((sa.flags & 0x40000000UL) ? 0 : bit);
                if (!syscall(Mask, 0L, &block, &old, 8L)) {
                    if (!(old & bit))
                        ((void (*)(int))sa.handler)(sig);
                    syscall(Mask, 2L, &old, 0L, 8L);
                    if (!(old & bit))
                        return 0;
                }
            }
        }
    }
    return syscall(SendSignal, pid, sig);
}
