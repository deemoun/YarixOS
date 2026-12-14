// LinuxRun has no asynchronous Linux signal frame. At a terminal wait boundary
// run the installed SIGWINCH callback on the waiting thread, then report EINTR.
#ifdef __aarch64__
#define RT_ACTION 134
#define RT_MASK 135
#define PPOLL 73
#define EPOLL 22
#else
#define RT_ACTION 13
#define RT_MASK 14
#define PPOLL 271
#define EPOLL 281
#endif

struct action { unsigned long handler, flags, rest[2]; };
struct timespec64 { long sec, ns; };

static int terminal_wait(int ep, long first, long second, long third, long fourth) {
    struct action act = {0};
    unsigned long mask = 0;
    int notify = !syscall(RT_ACTION, 28, 0L, &act, 8L) && act.handler > 1 &&
                 !syscall(RT_MASK, 0L, 0L, &mask, 8L) && !(mask & (1UL << 27));
    long nr = ep ? EPOLL : PPOLL;
    if (notify) nr = ep ? 0x59580004 : 0x59580003;
    long result = syscall(nr, first, second, third, fourth, ep ? 0L : 8L, 8L);
    if (!notify || result != 0x5958) return (int)result;
    unsigned long block = act.rest[1] | (1UL << 27);
    syscall(RT_MASK, 0L, &block, 0L, 8L);
    if (act.flags & 4) {
        long info[16] = {28};
        ((void (*)(int, void *, void *))act.handler)(28, info, 0);
    } else {
        ((void (*)(int))act.handler)(28);
    }
    syscall(RT_MASK, 2L, &mask, 0L, 8L);
    *__errno_location() = 4;
    return -1;
}

int poll(void *fds, unsigned long count, int ms) {
    struct timespec64 t = {ms / 1000, ms % 1000 * 1000000L};
    return terminal_wait(0, (long)fds, count, ms < 0 ? 0 : (long)&t, 0);
}

int epoll_wait(int fd, void *events, int max, int ms) {
    return terminal_wait(1, fd, (long)events, max, ms);
}

int ppoll(void *fds, unsigned long count, const struct timespec64 *timeout, const unsigned long *mask) {
    if (mask && (*mask & (1UL << 27)))
        return syscall(PPOLL, fds, count, timeout, mask, 8L);
    return terminal_wait(0, (long)fds, count, (long)timeout, (long)mask);
}
