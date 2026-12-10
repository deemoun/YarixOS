#include <errno.h>
#include <sys/stat.h>
#include <string.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/types.h>
#include <unistd.h>


/* The guest uses UTF-8 with bytewise C-locale collation. */
int strcoll(const char *left, const char *right) { return strcmp(left, right); }
int fseeko(FILE *f, off_t off, int whence) { return fseek(f, off, whence); }
off_t ftello(FILE *f) { return ftell(f); }


/* Native filesystems have fixed permission bits and no link creation API. */
int symlink(const char *source, const char *target) {
    (void)source;
    (void)target;
    errno = ENOTSUP;
    return -1;
}

int link(const char *source, const char *target) {
    (void)target;
    struct stat st;
    if (stat(source, &st)) return -1;
    errno = ENOTSUP;
    return -1;
}

static int fixed_mode(const struct stat *st, mode_t mode) {
    if ((st->st_mode & 07777) == (mode & 07777)) return 0;
    errno = ENOTSUP;
    return -1;
}

int chmod(const char *path, mode_t mode) {
    struct stat st;
    return stat(path, &st) < 0 ? -1 : fixed_mode(&st, mode);
}

int fchmod(int fd, mode_t mode) {
    struct stat st;
    return fstat(fd, &st) < 0 ? -1 : fixed_mode(&st, mode);
}

int strerror_r(int number, char *buffer, size_t capacity) {
    const char *message = strerror(number);
    size_t length = strlen(message);
    if (length >= capacity) return ERANGE;
    memcpy(buffer, message, length + 1);
    return 0;
}

extern long yarix_timezone_seconds(void);
const char __utc[] = "UTC";
static char local_zone[] = "Local";
char *tzname[2] = {local_zone, local_zone};
void __secs_to_zone(long long time, int local, int *dst, long *offset, long *opposite, const char **zone) {
    (void)time;
    (void)local;
    *dst = 0;
    *offset = yarix_timezone_seconds();
    if (opposite) *opposite = *offset;
    *zone = *offset ? local_zone : __utc;
}

#include <pwd.h>
#include <grp.h>
struct passwd *getpwuid(uid_t uid) {
    static struct passwd user = { .pw_name = "yarix", .pw_passwd = "x", .pw_uid = 0,
        .pw_gid = 0, .pw_gecos = "YarixOS", .pw_dir = "/data/home", .pw_shell = "/bin/sh" };
    return uid == user.pw_uid ? &user : NULL;
}
struct passwd *getpwnam(const char *name) {
    struct passwd *user = getpwuid(0);
    return strcmp(name, user->pw_name) == 0 ? user : NULL;
}
struct group *getgrgid(gid_t gid) {
    static char *members[] = { "yarix", NULL };
    static struct group group = { .gr_name = "yarix", .gr_passwd = "x", .gr_gid = 0, .gr_mem = members };
    return gid == group.gr_gid ? &group : NULL;
}

#include <time.h>
const char *__tm_to_tzname(const struct tm *tm) {
    return tm->__tm_zone == __utc ? __utc : local_zone;
}
