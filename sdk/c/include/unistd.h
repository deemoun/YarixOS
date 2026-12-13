#pragma once
#include <stddef.h>
#include <sys/types.h>
#define STDIN_FILENO 0
#define STDOUT_FILENO 1
#define STDERR_FILENO 2
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
#ifdef __cplusplus
extern "C" {
#endif
ssize_t read(int fd, void *buffer, size_t count);
ssize_t write(int fd, const void *buffer, size_t count);
off_t lseek(int fd, off_t offset, int whence);
int close(int fd);
int dup(int fd);
int dup2(int fd, int target);
char *getcwd(char *buffer, size_t size);
int chdir(const char *path);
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
uid_t getuid(void);
uid_t geteuid(void);
gid_t getgid(void);
gid_t getegid(void);
#define F_OK 0
#define X_OK 1
#define W_OK 2
#define R_OK 4
int access(const char *, int);
int link(const char *, const char *);
int symlink(const char *, const char *);
int gethostname(char *, size_t);
#endif
#ifdef __cplusplus
}
#endif
