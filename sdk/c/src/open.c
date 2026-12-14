#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>
extern int ftruncate(int, off_t);
#include <stdarg.h>
extern int yarix_open_mode(const char *, int, mode_t);
int open(const char *path, int flags, ...) {
    mode_t mode = 0666;
    if (flags & O_CREAT) {
        va_list ap;
        va_start(ap, flags);
        mode = va_arg(ap, mode_t);
        va_end(ap);
    }
    return yarix_open_mode(path, flags, mode);
}

#include <sys/ioctl.h>
extern int yarix_fd_flags(int, int, int);
int fcntl(int fd, int command, ...) {
    int flags = 0;
    if (command == F_SETFD || command == F_SETFL || command == F_DUPFD || command == F_DUPFD_CLOEXEC) {
        va_list ap;
        va_start(ap, command);
        flags = va_arg(ap, int);
        va_end(ap);
    }
    return yarix_fd_flags(fd, command, flags);
}
extern int yarix_winsize(int, struct winsize *);
extern int yarix_setsize(int, const struct winsize *);
extern int yarix_claim_tty(int);
int ioctl(int fd, unsigned long request, ...) {
    if (request == TIOCSCTTY) return yarix_claim_tty(fd);
    if (request != TIOCGWINSZ && request != TIOCSWINSZ) {
        errno = ENOTSUP;
        return -1;
    }
    va_list ap;
    va_start(ap, request);
    struct winsize *out = va_arg(ap, struct winsize *);
    va_end(ap);
    return request == TIOCSWINSZ ? yarix_setsize(fd, out) : yarix_winsize(fd, out);
}

int truncate(const char *path, off_t length) {
    if (length < 0) {
        errno = EINVAL;
        return -1;
    }
    int fd = open(path, O_WRONLY);
    if (fd < 0) return -1;
    int result = ftruncate(fd, length);
    int saved_errno = errno;
    int closed = close(fd);
    if (result < 0) errno = saved_errno;
    return result < 0 ? result : closed;
}

/* Resolve components in order so "missing/.." still fails lookup. */
char *realpath(const char *path, char *out) {
    if (!path || !*path) {
        errno = path ? ENOENT : EINVAL;
        return NULL;
    }
    /* yarixos_abi::limits::PATH_MAX, including space here for the terminator. */
    const size_t capacity = 4096;
    char *resolved = malloc(capacity);
    if (!resolved) return NULL;
    if (*path == '/') strcpy(resolved, "/");
    else if (!getcwd(resolved, capacity)) goto fail;
    size_t used = strlen(resolved);
    while (*path) {
        while (*path == '/') ++path;
        if (!*path) break;
        const char *start = path;
        while (*path && *path != '/') ++path;
        size_t count = (size_t)(path - start);
        if (count == 1 && start[0] == '.') continue;
        if (count == 2 && start[0] == '.' && start[1] == '.') {
            while (used > 1 && resolved[used - 1] != '/') --used;
            if (used > 1) --used;
            resolved[used] = 0;
            continue;
        }
        if (count >= capacity - used - (used > 1)) {
            errno = ENAMETOOLONG;
            goto fail;
        }
        if (used > 1) resolved[used++] = '/';
        memcpy(resolved + used, start, count);
        used += count;
        resolved[used] = 0;
        struct stat entry;
        if (stat(resolved, &entry)) goto fail;
        if (*path && !S_ISDIR(entry.st_mode)) {
            errno = ENOTDIR;
            goto fail;
        }
    }
    if (!out) return resolved;
    memcpy(out, resolved, used + 1);
    free(resolved);
    return out;
fail:
    free(resolved);
    return NULL;
}

extern uid_t yarix_uid(void);
uid_t getuid(void) { return yarix_uid(); }
uid_t geteuid(void) { return yarix_uid(); }
gid_t getgid(void) { return yarix_uid(); }
gid_t getegid(void) { return yarix_uid(); }

int gethostname(char *name, size_t capacity) {
    static const char hostname[] = "yarix";
    if (capacity < sizeof(hostname)) {
        memcpy(name, hostname, capacity);
        errno = ENAMETOOLONG;
        return -1;
    }
    memcpy(name, hostname, sizeof(hostname));
    return 0;
}

/* Ports with their own crash reporting may override this fallback. */
__attribute__((weak, noreturn)) void abort(void) { exit(134); }

#include <pty.h>
#include <sys/wait.h>

int login_tty(int slave) {
    if (setsid() < 0 || ioctl(slave, TIOCSCTTY, 0) < 0)
        return -1;
    for (int i = 0; i < 3; ++i)
        if (dup2(slave, i) < 0)
            return -1;
    if (slave > 2) close(slave);
    return 0;
}

pid_t forkpty(int *master, char *name, const struct termios *modes, const struct winsize *size) {
    int m, s, ready[2];
    if (!master) { errno = EINVAL; return -1; }
    if (openpty(&m, &s, name, modes, size)) return -1;
    if (pipe(ready)) {
        int error = errno;
        close(m);
        close(s);
        errno = error;
        return -1;
    }
    pid_t child = fork();
    int error = errno;
    if (!child) {
        close(m);
        close(ready[0]);
        error = login_tty(s) ? errno : 0;
        if (write(ready[1], &error, sizeof error) != sizeof error || error) _exit(127);
        close(ready[1]);
        return 0;
    }
    close(s);
    close(ready[1]);
    if (child > 0 && read(ready[0], &error, sizeof error) != sizeof error) error = EIO;
    close(ready[0]);
    if (child < 0 || error) {
        close(m);
        if (child > 0) waitpid(child, NULL, 0);
        errno = error;
        return -1;
    }
    *master = m;
    return child;
}
