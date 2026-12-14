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

#include <stdio.h>
#include <sys/mman.h>
#include <semaphore.h>

extern int yarix_pts(int, int);
int posix_openpt(int flags) { return open("/dev/ptmx", flags); }
int grantpt(int fd) { return yarix_pts(fd, 0) < 0 ? -1 : 0; }
int unlockpt(int fd) { return yarix_pts(fd, 1) < 0 ? -1 : 0; }
int ptsname_r(int fd, char *buf, size_t len) {
    int n = yarix_pts(fd, 0);
    if (n < 0) return errno;
    if (!buf) return EINVAL;
    return snprintf(buf, len, "/dev/pts/%d", n) >= (int)len ? ERANGE : 0;
}
char *ptsname(int fd) {
    static char buf[32];
    int rc = ptsname_r(fd, buf, sizeof buf);
    if (rc) { errno = rc; return NULL; }
    return buf;
}

// File-backed IPC uses a separate name space per account and object type.
static int ipc_path(char *path, const char *kind, const char *name) {
    if (!name) { errno = EINVAL; return -1; }
    if (*name == '/') name++;
    else if (strcmp(kind,"shm")) { errno = EINVAL; return -1; }
    if (!*name || strchr(name, '/')) {
        errno = EINVAL;
        return -1;
    }
    if (strlen(name) > 127) { errno = ENAMETOOLONG; return -1; }
    snprintf(path, 192, "/data/.%s-%u-%s", kind, (unsigned)getuid(), name);
    return 0;
}
int shm_open(const char *name, int flags, mode_t mode) {
    char path[192];
    if (ipc_path(path, "shm", name)) return -1;
    if (flags & ~(O_CREAT|O_EXCL|O_TRUNC|O_RDWR|O_CLOEXEC)) { errno=EINVAL; return -1; }
    return open(path, flags | O_CLOEXEC, mode);
}
int shm_unlink(const char *name) {
    char path[192];
    return ipc_path(path, "shm", name) ? -1 : unlink(path);
}
int sem_unlink(const char *name) {
    char path[192];
    if (name && !*name) { errno = ENOENT; return -1; }
    return ipc_path(path, "sem", name) ? -1 : unlink(path);
}
sem_t *sem_open(const char *name, int flags, ...) {
    char path[192];
    if (ipc_path(path, "sem", name)) return SEM_FAILED;
    if (flags & ~(O_CREAT|O_EXCL)) { errno=EINVAL; return SEM_FAILED; }
    int fd = -1;
    if (flags & O_CREAT) {
        va_list ap;
        va_start(ap, flags);
        mode_t mode = va_arg(ap, mode_t);
        unsigned value = va_arg(ap, unsigned);
        va_end(ap);
        if (value > SEM_VALUE_MAX) { errno=EINVAL; return SEM_FAILED; }
        fd = open(path, O_CREAT|O_EXCL|O_RDWR|O_CLOEXEC, mode);
        if (fd < 0 && ((flags & O_EXCL) || errno != EEXIST)) return SEM_FAILED;
        if (fd >= 0 && write(fd, &value, sizeof value) != sizeof value) {
            int e = errno;
            close(fd);
            unlink(path);
            errno = e;
            return SEM_FAILED;
        }
    }
    if (fd < 0) fd = open(path, O_RDWR|O_CLOEXEC);
    if (fd < 0) return SEM_FAILED;
    struct stat st;
    if (fstat(fd, &st) || st.st_size != sizeof(sem_t)) {
        close(fd);
        errno=EAGAIN;
        return SEM_FAILED;
    }
    void *p = mmap(NULL, sizeof(sem_t), PROT_READ|PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    return p == MAP_FAILED ? SEM_FAILED : p;
}
int sem_close(sem_t *s) { return munmap(s, sizeof *s); }

#include "mqueue.inc"
