// glibc clients use posix_spawnp to submit a file to the desktop. The opener
// accepts one absolute file argument, owns its stdio, and returns a real child PID.
extern void *dlsym(void *, const char *);
extern int strcmp(const char *, const char *);
extern long syscall(long, ...);
extern int *__errno_location(void);

typedef int (*spawn_fn)(int *, const char *, const void *, const void *, char *const *, char *const *);

int posix_spawnp(int *pid, const char *file, const void *actions, const void *attr,
                 char *const argv[], char *const envp[]) {
    if ((!strcmp(file, "xdg-open") || !strcmp(file, "/bin/xdg-open")) &&
        argv && argv[0] && argv[1] && argv[1][0] == '/' && !argv[2]) {
        long child = syscall(0x59580001, argv[1]);
        if (child < 0) return *__errno_location();
        if (pid) *pid = (int)child;
        return 0;
    }
    spawn_fn next = (spawn_fn)dlsym((void *)-1L, "posix_spawnp");
    return next ? next(pid, file, actions, attr, argv, envp) : 38;
}

#include "terminal-wait.c"
#include "pcm-output.c"
#include "python-input.c"
