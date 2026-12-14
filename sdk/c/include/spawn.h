#pragma once
#include <sys/types.h>
typedef struct { void *state; } posix_spawn_file_actions_t;
#include <errno.h>
#define POSIX_SPAWN_SETPGROUP 2
typedef struct { int flags; pid_t group; } posix_spawnattr_t;
static inline int posix_spawnattr_init(posix_spawnattr_t *a) { a->flags = a->group = 0; return 0; }
static inline int posix_spawnattr_destroy(posix_spawnattr_t *a) { (void)a; return 0; }
static inline int posix_spawnattr_setflags(posix_spawnattr_t *a, short flags) {
    if (flags & ~POSIX_SPAWN_SETPGROUP) return ENOTSUP;
    a->flags = flags;
    return 0;
}
static inline int posix_spawnattr_getflags(const posix_spawnattr_t *a, short *flags) {
    *flags = (short)a->flags;
    return 0;
}
static inline int posix_spawnattr_setpgroup(posix_spawnattr_t *a, pid_t group) {
    if (group < 0) return EINVAL;
    a->group = group;
    return 0;
}
static inline int posix_spawnattr_getpgroup(const posix_spawnattr_t *a, pid_t *group) {
    *group = a->group;
    return 0;
}
#ifdef __cplusplus
extern "C" {
#endif
int posix_spawn_file_actions_init(posix_spawn_file_actions_t *);
int posix_spawn_file_actions_destroy(posix_spawn_file_actions_t *);
int posix_spawn_file_actions_addopen(posix_spawn_file_actions_t *, int, const char *, int, mode_t);
int posix_spawn_file_actions_addclose(posix_spawn_file_actions_t *, int);
int posix_spawn_file_actions_adddup2(posix_spawn_file_actions_t *, int, int);
int posix_spawnp(pid_t *, const char *, const posix_spawn_file_actions_t *, const posix_spawnattr_t *, char *const [], char *const []);
int posix_spawn(pid_t *, const char *, const posix_spawn_file_actions_t *,
                const posix_spawnattr_t *, char *const [], char *const []);
int yarix_spawn(pid_t *, const char *, const posix_spawn_file_actions_t *,
                char *const [], char *const [], const char *cwd, int detached);
int yarix_terminate_child(pid_t);
extern char **environ;
#ifdef __cplusplus
}
#endif
