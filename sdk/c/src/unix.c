#include <sys/select.h>
#include <poll.h>
#include <spawn.h>
#include <unistd.h>
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <limits.h>

int select(int n, fd_set *r, fd_set *w, fd_set *x, struct timeval *t) {
    struct pollfd f[64];
    int m = 0, ms = -1, ready = 0;
    if (n < 0 || n > FD_SETSIZE)
        goto invalid;
    if (t) {
        if (t->tv_sec < 0 || t->tv_sec > INT_MAX / 1000 || t->tv_usec < 0 || t->tv_usec >= 1000000)
            goto invalid;
        long delay = t->tv_sec * 1000 + (t->tv_usec + 999) / 1000;
        if (delay > INT_MAX)
            goto invalid;
        ms = delay;
    }
    for (int i = 0; i < n; i++) {
        int mask = (r && FD_ISSET(i, r) ? POLLIN : 0) | (w && FD_ISSET(i, w) ? POLLOUT : 0) |
                   (x && FD_ISSET(i, x) ? POLLPRI : 0);
        if (!mask)
            continue;
        if (m == 64)
            goto invalid;
        f[m++] = (struct pollfd){i, mask, 0};
    }
    if (poll(f, m, ms) < 0)
        return -1;
    for (int j = 0; j < m; j++)
        if (f[j].revents & POLLNVAL) {
            errno = EBADF;
            return -1;
        }
    if (r)
        FD_ZERO(r);
    if (w)
        FD_ZERO(w);
    if (x)
        FD_ZERO(x);
    for (int j = 0; j < m; j++) {
        int e = f[j].revents, q = f[j].events, i = f[j].fd;
        if ((q & POLLIN) && (e & (POLLIN | POLLHUP | POLLERR))) {
            FD_SET(i, r);
            ready++;
        }
        if ((q & POLLOUT) && (e & (POLLOUT | POLLERR))) {
            FD_SET(i, w);
            ready++;
        }
        if ((q & POLLPRI) && (e & POLLPRI)) {
            FD_SET(i, x);
            ready++;
        }
    }
    return ready;
invalid:
    errno = EINVAL;
    return -1;
}

static int path_launch(int replace, pid_t *pid, const char *name, const posix_spawn_file_actions_t *actions,
                 const posix_spawnattr_t *attr, char *const argv[], char *const envp[]) {
    if (!*name)
        return ENOENT;
    if (strchr(name, '/'))
        return replace ? (execve(name, argv, envp), errno) : posix_spawn(pid, name, actions, attr, argv, envp);
    const char *path = getenv("PATH");
    if (!path)
        path = "/bin:/usr/bin";
    int failure = ENOENT;
    for (;;) {
        size_t len = strcspn(path, ":");
        char *file = malloc(len + strlen(name) + 2);
        if (!file)
            return ENOMEM;
        memcpy(file, path, len);
        if (len)
            file[len++] = '/';
        strcpy(file + len, name);
        int result = replace ? (execve(file, argv, envp), errno) : posix_spawn(pid, file, actions, attr, argv, envp);
        free(file);
        if (result == EACCES)
            failure = result;
        else if (result != ENOENT && result != ENOTDIR)
            return result;
        path = strchr(path, ':');
        if (!path)
            break;
        ++path;
    }
    return failure;
}

int posix_spawnp(pid_t *pid, const char *name, const posix_spawn_file_actions_t *actions,
                 const posix_spawnattr_t *attr, char *const argv[], char *const envp[]) {
    return path_launch(0, pid, name, actions, attr, argv, envp);
}

int execvp(const char *name, char *const argv[]) {
    errno = path_launch(1, NULL, name, NULL, NULL, argv, environ);
    return -1;
}

/* Reproducible per-process PRNG for retry jitter. Not a source of entropy. */
#include <stdatomic.h>
static _Atomic unsigned long random_state = 1;
void srand(unsigned seed) { atomic_store(&random_state, seed); }
int rand(void) {
    unsigned long old = atomic_load(&random_state), next;
    do {
        next = old * 6364136223846793005UL + 1442695040888963407UL;
    } while (!atomic_compare_exchange_weak(&random_state, &old, next));
    return next >> 33;
}

size_t strlcpy(char *dst, const char *src, size_t cap) {
    size_t len = strlen(src);
    if (cap) {
        size_t n = len < cap ? len : cap - 1;
        memcpy(dst, src, n);
        dst[n] = 0;
    }
    return len;
}

size_t strlcat(char *dst, const char *src, size_t cap) {
    size_t used = strnlen(dst, cap);
    if (used == cap) return used + strlen(src);
    return used + strlcpy(dst + used, src, cap - used);
}

char *strsep(char **next, const char *delimiters) {
    char *token = *next;
    if (!token) return NULL;
    char *end = token + strcspn(token, delimiters);
    if (*end) {
        *end = 0;
        *next = end + 1;
    } else {
        *next = NULL;
    }
    return token;
}
