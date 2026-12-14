/* Exercise open file descriptions and devpts across a fresh exec. */
#include <errno.h>
#include <fcntl.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
#include <time.h>
#define CHECK(x) do { if (!(x)) { printf("fs_tty failed line %d errno %d\n", __LINE__, errno); return 1; } } while (0)

int main(int argc, char **argv) {
    char c;
    if (argc == 2) {
        int slave = open(argv[1], O_RDWR);
        CHECK(slave >= 0 && isatty(slave));
        CHECK(write(slave, "X", 1) == 1);
        return 0;
    }
    const char *a = "/data/lock-a", *b = "/data/lock-b";
    int old = open(a, O_CREAT | O_TRUNC | O_RDWR, 0600);
    int fd = open(b, O_CREAT | O_TRUNC | O_RDWR, 0600);
    struct stat st;
    CHECK(old >= 0 && fd >= 0);
    CHECK(write(old, "O", 1) == 1);
    CHECK(pwrite(fd, "N", 1, 1048576) == 1);
    CHECK(rename(b, a) == 0);
    CHECK(pread(old, &c, 1, 0) == 1 && c == 'O');
    CHECK(fstat(old, &st) == 0 && st.st_nlink == 0);
    CHECK(fchown(old, getuid(), (gid_t)-1) == 0);
    CHECK(fchown(old, getuid() + 1, (gid_t)-1) < 0);
    CHECK(close(old) == 0);
    CHECK(lseek(fd, 0, SEEK_HOLE) == 0);
    CHECK(lseek(fd, 0, SEEK_DATA) == 1048576);
    CHECK(lseek(fd, 1048576, SEEK_HOLE) == 1048577);
    CHECK(lseek(fd, 1048577, SEEK_DATA) < 0 && errno == ENXIO);
    CHECK(lseek(fd, 0, SEEK_CUR) == 1048577);
    CHECK(pread(fd, &c, 1, 524288) == 1 && c == 0);
    CHECK(fchmod(fd, 0640) == 0);
    CHECK(stat(a, &st) == 0 && (st.st_mode & 0777) == 0640 && st.st_size == 1048577);
    CHECK(flock(fd, LOCK_EX) == 0);
    int sync[2], status;
    CHECK(pipe(sync) == 0);
    pid_t child = fork();
    CHECK(child >= 0);
    if (!child) {
        close(sync[0]);
        close(fd);
        int other = open(a, O_RDWR);
        CHECK(other >= 0);
        CHECK(flock(other, LOCK_EX | LOCK_NB) == -1 && errno == EAGAIN);
        CHECK(write(sync[1], "R", 1) == 1);
        CHECK(flock(other, LOCK_EX) == 0);
        CHECK(unlink(a) == 0 && pread(other, &c, 1, 1048576) == 1 && c == 'N');
        return 0;
    }
    close(sync[1]);
    CHECK(read(sync[0], &c, 1) == 1);
    close(sync[0]);
    nanosleep(&(struct timespec){0, 30000000}, NULL);
    close(fd);
    CHECK(waitpid(child, &status, 0) == child && status == 0);
    int master = posix_openpt(O_RDWR | O_CLOEXEC);
    CHECK(master >= 0 && grantpt(master) == 0);
    char name[64];
    CHECK(!ptsname_r(master, name, sizeof name));
    CHECK(open(name, O_RDWR) < 0 && errno == EACCES);
    CHECK(unlockpt(master) == 0);
    char *args[] = {"/data/fs_tty", name, NULL};
    CHECK(!posix_spawn(&child, args[0], NULL, NULL, args, environ));
    CHECK(waitpid(child, &status, 0) == child && status == 0);
    CHECK(read(master, &c, 1) == 1 && c == 'X');
    close(master);
    CHECK(open(name, O_RDWR) < 0 && errno == ENOENT);
    puts("fs_tty PASS");
    return 0;
}
