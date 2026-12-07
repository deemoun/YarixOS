#include <errno.h>
#include <fcntl.h>
extern int yarix_open(const char *, int);

/* YarixOS currently assigns mode bits at file creation. */
int open(const char *path, int flags, ...) {
    return yarix_open(path, flags);
}

#include <stdarg.h>
#include <sys/ioctl.h>
extern int yarix_fd_flags(int, int, int);
int fcntl(int fd, int command, ...) {
    int flags = 0;
    if (command == F_SETFD) {
        va_list ap;
        va_start(ap, command);
        flags = va_arg(ap, int);
        va_end(ap);
    }
    return yarix_fd_flags(fd, command, flags);
}
extern int yarix_winsize(int, struct winsize *);
int ioctl(int fd, unsigned long request, ...) {
    if (request != TIOCGWINSZ) {
        errno = ENOTSUP;
        return -1;
    }
    va_list ap;
    va_start(ap, request);
    struct winsize *out = va_arg(ap, struct winsize *);
    va_end(ap);
    return yarix_winsize(fd, out);
}
