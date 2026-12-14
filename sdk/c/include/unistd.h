#pragma once
#include <stddef.h>
#include <sys/types.h>
#define STDIN_FILENO 0
#define STDOUT_FILENO 1
#define STDERR_FILENO 2
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
#define SEEK_DATA 3
#define SEEK_HOLE 4
#ifdef __cplusplus
extern "C" {
#endif
ssize_t read(int fd, void *buffer, size_t count);
ssize_t write(int fd, const void *buffer, size_t count);
ssize_t pread(int, void *, size_t, off_t);
ssize_t pwrite(int, const void *, size_t, off_t);
off_t lseek(int fd, off_t offset, int whence);
unsigned sleep(unsigned);
int close(int fd);
int dup(int fd);
int dup2(int fd, int target);
char *getcwd(char *buffer, size_t size);
int chdir(const char *path);
int fchown(int, uid_t, gid_t);
int chown(const char *, uid_t, gid_t);
int unlink(const char *path);
ssize_t readlink(const char *path, char *buffer, size_t size);
int truncate(const char *path, off_t length);
int rmdir(const char *path);
int pipe(int ends[2]);
int pipe2(int ends[2], int flags);
int isatty(int fd);
#ifdef __YARIXOS__
#define _SC_PAGESIZE 30
#define _SC_PAGE_SIZE _SC_PAGESIZE
#define _SC_NPROCESSORS_ONLN 84
#define _PC_NAME_MAX 3
long pathconf(const char *, int);
long sysconf(int);
int getpagesize(void);
int fsync(int);
int fdatasync(int);
int ftruncate(int, off_t);
pid_t getpid(void);
pid_t fork(void);
int execve(const char *, char *const [], char *const []);
int execv(const char *, char *const []);
int execvp(const char *, char *const []);
void _exit(int) __attribute__((noreturn));
pid_t getppid(void);
pid_t getpgrp(void);
pid_t getsid(pid_t);
pid_t setsid(void);
pid_t tcgetpgrp(int);
int tcsetpgrp(int, pid_t);
pid_t tcgetsid(int);
pid_t getpgid(pid_t);
int setpgid(pid_t, pid_t);
uid_t getuid(void);
uid_t geteuid(void);
gid_t getgid(void);
gid_t getegid(void);
#define F_OK 0
#define X_OK 1
#define W_OK 2
#define R_OK 4
int access(const char *, int);
#ifdef __YARIX_STAT_V2
int link(const char *, const char *) __asm__("yarix_link");
#else
int link(const char *, const char *);
#endif
#ifdef __YARIX_STAT_V2
int symlink(const char *, const char *) __asm__("yarix_symlink");
#else
int symlink(const char *, const char *);
#endif
int gethostname(char *, size_t);
#endif
#ifdef __cplusplus
}
#endif

#ifdef __cplusplus
extern "C" {
#endif
int pause(void);
unsigned alarm(unsigned);
#ifdef __cplusplus
}
#endif
#define _SC_REALTIME_SIGNALS 31
#define _SC_THREAD_ATTR_STACKADDR 67
#define _SC_THREAD_ATTR_STACKSIZE 68
#define _SC_THREAD_STACK_MIN 75
#define _SC_THREAD_PROCESS_SHARED 82
#define _SC_CPUTIME 138
#define _SC_THREAD_CPUTIME 139
#define _SC_MONOTONIC_CLOCK 149
#define _SC_TIMER_MAX 35
#define _SC_MAPPED_FILES 16
#define _SC_CLOCK_SELECTION 137
#define _SC_ASYNCHRONOUS_IO 12
#define _SC_AIO_MAX 24
#define _SC_AIO_PRIO_DELTA_MAX 25
#define _SC_AIO_LISTIO_MAX 23
