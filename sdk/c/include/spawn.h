#pragma once
#include <sys/types.h>
typedef struct { void *state; } posix_spawn_file_actions_t;
typedef struct { int reserved; } posix_spawnattr_t;
#ifdef __cplusplus
extern "C" {
#endif
int posix_spawn_file_actions_init(posix_spawn_file_actions_t *);
int posix_spawn_file_actions_destroy(posix_spawn_file_actions_t *);
int posix_spawn_file_actions_addopen(posix_spawn_file_actions_t *, int, const char *, int, mode_t);
int posix_spawn_file_actions_addclose(posix_spawn_file_actions_t *, int);
int posix_spawn_file_actions_adddup2(posix_spawn_file_actions_t *, int, int);
int posix_spawn(pid_t *, const char *, const posix_spawn_file_actions_t *,
                const posix_spawnattr_t *, char *const [], char *const []);
int yarix_spawn(pid_t *, const char *, const posix_spawn_file_actions_t *,
                char *const [], char *const [], const char *cwd, int detached);
int yarix_terminate_child(pid_t);
extern char **environ;
#ifdef __cplusplus
}
#endif
