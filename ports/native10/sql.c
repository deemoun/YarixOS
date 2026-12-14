// Single-connection SQLite VFS. A guest-wide exclusive file guards all database
// operations by this CLI, including recovery and close. No WAL or ATTACH.
#include "sqlite3.h"
#include <stdio.h>
#include <time.h>
#include <string.h>
#include <unistd.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <errno.h>

typedef struct {
    sqlite3_file base;
    int fd, level;
} File;
static int finish(sqlite3_file *f) {
    return close(((File *)f)->fd) ? SQLITE_IOERR_CLOSE : SQLITE_OK;
}
static int load(sqlite3_file *f, void *p, int n, sqlite3_int64 off) {
    while (n) {
        ssize_t r = pread(((File *)f)->fd, p, n, off);
        if (r < 0)
            return SQLITE_IOERR_READ;
        if (!r) {
            memset(p, 0, n);
            return SQLITE_IOERR_SHORT_READ;
        }
        p = (char *)p + r;
        off += r;
        n -= r;
    }
    return SQLITE_OK;
}
static int store(sqlite3_file *f, const void *p, int n, sqlite3_int64 off) {
    while (n) {
        ssize_t w = pwrite(((File *)f)->fd, p, n, off);
        if (w <= 0)
            return SQLITE_IOERR_WRITE;
        p = (const char *)p + w;
        off += w;
        n -= w;
    }
    return SQLITE_OK;
}
static int resize(sqlite3_file *f, sqlite3_int64 n) {
    return ftruncate(((File *)f)->fd, n) ? SQLITE_IOERR_TRUNCATE : 0;
}
static int sync_file(sqlite3_file *f, int flags) {
    return fsync(((File *)f)->fd) ? SQLITE_IOERR_FSYNC : 0;
}
static int length(sqlite3_file *f, sqlite3_int64 *out) {
    struct stat st;
    if (fstat(((File *)f)->fd, &st))
        return SQLITE_IOERR_FSTAT;
    *out = st.st_size;
    return 0;
}
static int level(sqlite3_file *f, int n) {
    ((File *)f)->level = n;
    return 0;
}
static int reserved(sqlite3_file *f, int *out) {
    *out = ((File *)f)->level >= SQLITE_LOCK_RESERVED;
    return 0;
}
static int control(sqlite3_file *f, int op, void *arg) { return SQLITE_NOTFOUND; }
static int sector(sqlite3_file *f) { return 4096; }
static int caps(sqlite3_file *f) { return 0; }
static const sqlite3_io_methods io = {1,     finish, load,     store,   resize, sync_file, length,
                                      level, level,  reserved, control, sector, caps};
static int start(sqlite3_vfs *v, const char *name, sqlite3_file *file, int flags, int *result) {
    File *f = (File *)file;
    f->base.pMethods = NULL;
    if (!name || !(flags & (SQLITE_OPEN_MAIN_DB | SQLITE_OPEN_MAIN_JOURNAL)))
        return SQLITE_CANTOPEN;
    int mode = (flags & SQLITE_OPEN_READWRITE) ? O_RDWR : O_RDONLY;
    if (flags & SQLITE_OPEN_CREATE)
        mode |= O_CREAT;
    if (flags & SQLITE_OPEN_EXCLUSIVE)
        mode |= O_EXCL;
    f->fd = open(name, mode, 0600);
    if (f->fd < 0)
        return SQLITE_CANTOPEN;
    f->level = 0;
    f->base.pMethods = &io;
    if (result)
        *result = flags;
    return 0;
}
static int del(sqlite3_vfs *v, const char *name, int syncdir) {
    if (!unlink(name))
        return 0;
    return errno == ENOENT ? SQLITE_IOERR_DELETE_NOENT : SQLITE_IOERR_DELETE;
}
static int exists(sqlite3_vfs *v, const char *name, int mode, int *out) {
    *out = !access(name, mode == SQLITE_ACCESS_READWRITE ? 6 : mode == SQLITE_ACCESS_READ ? 4 : 0);
    return !*out && errno != ENOENT && errno != EACCES ? SQLITE_IOERR_ACCESS : 0;
}
static int full(sqlite3_vfs *v, const char *name, int n, char *out) {
    if (*name != '/' || strlen(name) >= (size_t)n)
        return SQLITE_CANTOPEN;
    strcpy(out, name);
    return 0;
}
extern int yarix_entropy(void *, int);
static int random_bytes(sqlite3_vfs *v, int n, char *out) { return yarix_entropy(out, n); }
static int delay(sqlite3_vfs *v, int us) {
    struct timespec t = {us / 1000000, (us % 1000000) * 1000};
    return nanosleep(&t, NULL) ? 0 : us;
}
static int now(sqlite3_vfs *v, double *out) {
    struct timespec t;
    if (clock_gettime(CLOCK_REALTIME, &t))
        return SQLITE_ERROR;
    *out = 2440587.5 + (t.tv_sec + t.tv_nsec / 1e9) / 86400.;
    return 0;
}
static sqlite3_vfs vfs = {.iVersion = 1,
                          .szOsFile = sizeof(File),
                          .mxPathname = 512,
                          .zName = "yarix",
                          .xOpen = start,
                          .xDelete = del,
                          .xAccess = exists,
                          .xFullPathname = full,
                          .xRandomness = random_bytes,
                          .xSleep = delay,
                          .xCurrentTime = now};
int sqlite3_os_init(void) { return sqlite3_vfs_register(&vfs, 1); }
int sqlite3_os_end(void) { return SQLITE_OK; }
static int row(void *ctx, int n, char **values, char **names) {
    for (int i = 0; i < n; i++)
        printf("%s%s", i ? "|" : "", values[i] ? values[i] : "NULL");
    putchar('\n');
    return 0;
}
int main(int argc, char **argv) {
    if (argc == 2 && !strcmp(argv[1], "-version")) {
        puts(sqlite3_libversion());
        return 0;
    }
    if (argc != 3) {
        fprintf(stderr, "usage: sqlite3 /data/db 'SQL' or sqlite3 :memory: 'SQL'\n");
        return 2;
    }
    const char *lock = "/data/.yarix-sqlite.lock";
    int guard = -1;
    if (strcmp(argv[1], ":memory:")) {
        if (!strcmp(argv[1], lock))
            return 2;
        guard = open(lock, O_CREAT | O_EXCL | O_WRONLY, 0600);
        if (guard < 0) {
            fprintf(stderr, "database lock unavailable\n");
            return 1;
        }
    }
    sqlite3 *db = NULL;
    int rc = sqlite3_open(argv[1], &db);
    if (!rc) {
        sqlite3_limit(db, SQLITE_LIMIT_ATTACHED, 0);
        sqlite3_db_config(db, SQLITE_DBCONFIG_DEFENSIVE, 1, NULL);
        rc = sqlite3_exec(db, argv[2], row, NULL, NULL);
    }
    if (rc)
        fprintf(stderr, "sqlite3: %s (%d)\n", sqlite3_errmsg(db), sqlite3_extended_errcode(db));
    if (sqlite3_close(db))
        rc = 1;
    if (guard >= 0) {
        close(guard);
        if (unlink(lock))
            rc = 1;
    }
    return rc != 0;
}
