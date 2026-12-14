#pragma once
#include <sys/types.h>
#include <sys/yarix_timespec.h>
#define S_ISUID 04000
#define S_ISGID 02000
#define S_ISVTX 01000
#define S_IFMT  0170000
#define S_IFDIR 0040000
#define S_IFLNK 0120000
#define S_ISLNK(m) (((m) & S_IFMT) == S_IFLNK)
#define S_IFREG 0100000
#define S_IFCHR 0020000
#define S_IFBLK 0060000
#define S_IFIFO 0010000
#define S_IFSOCK 0140000
#define S_ISBLK(m) (((m) & S_IFMT) == S_IFBLK)
#define S_ISFIFO(m) (((m) & S_IFMT) == S_IFIFO)
#define S_ISSOCK(m) (((m) & S_IFMT) == S_IFSOCK)
#define S_IRWXU 0700
#define S_IRWXG 0070
#define S_IRWXO 0007
#define S_IRUSR 0400
#define S_IWUSR 0200
#define S_IXUSR 0100
#define S_IRGRP 0040
#define S_IWGRP 0020
#define S_IXGRP 0010
#define S_IROTH 0004
#define S_IWOTH 0002
#define S_IXOTH 0001
#define S_ISDIR(m) (((m) & S_IFMT) == S_IFDIR)
#define S_ISREG(m) (((m) & S_IFMT) == S_IFREG)
#define S_ISCHR(m) (((m) & S_IFMT) == S_IFCHR)
struct stat {
    unsigned long st_dev, st_ino;
    off_t st_size;
    long st_mtime;
    mode_t st_mode;
    unsigned int st_nlink;
#ifdef __YARIX_STAT_V2
    uid_t st_uid;
    gid_t st_gid;
    long st_ctime, st_atime, st_blocks, st_blksize;
    struct timespec st_mtim, st_ctim, st_atim, st_birthtim;
#endif
};
#ifdef __cplusplus
extern "C" {
#endif
#define UTIME_NOW 1073741823L
#define UTIME_OMIT 1073741822L
int futimens(int, const struct timespec [2]);
mode_t umask(mode_t);
#ifdef __YARIX_STAT_V2
int stat(const char *, struct stat *) __asm__("yarix_stat_v2");
int lstat(const char *, struct stat *) __asm__("yarix_lstat_v2");
int fstat(int, struct stat *) __asm__("yarix_fstat_v2");
#else
int stat(const char *path, struct stat *out);
int lstat(const char *path, struct stat *out);
int fstat(int fd, struct stat *out);
#endif
#ifdef __YARIX_STAT_V2
int chmod(const char *, mode_t) __asm__("yarix_chmod");
#else
int chmod(const char *, mode_t);
#endif
#ifdef __YARIX_STAT_V2
int fchmod(int, mode_t) __asm__("yarix_fchmod");
#else
int fchmod(int, mode_t);
#endif
int mkdir(const char *path, mode_t mode);
#ifdef __cplusplus
}
#endif
