#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <sys/stat.h>
#include <unistd.h>

#define CHECK(expr) do { if (!(expr)) return __LINE__; } while (0)

static int same(const char *a, const char *b) {
    while (*a && *a == *b) { ++a; ++b; }
    return *a == *b;
}

int main(int argc, char **argv) {
    CHECK(argc == 2 && chdir(argv[1]) == 0);
    char cwd[256];
    CHECK(getcwd(cwd, sizeof cwd) == cwd && same(cwd, argv[1]));
    CHECK(!getcwd(cwd, 2) && errno == ERANGE);
    CHECK(chdir("") == -1 && errno == ENOENT);
    CHECK(mkdir("dir-test", 0755) == 0 && chdir("dir-test") == 0);
    DIR *dir = opendir(".");
    CHECK(dir);
    errno = 0;
    CHECK(!readdir(dir) && errno == 0 && closedir(dir) == 0);
    int fd = open("part", O_RDWR | O_CREAT | O_EXCL, 0644);
    CHECK(fd >= 0 && write(fd, "abc", 3) == 3);
    CHECK(rename("./part", "../dir-test/file") == 0);
    struct stat by_name, by_fd;
    CHECK(stat("file", &by_name) == 0 && fstat(fd, &by_fd) == 0);
    CHECK(S_ISREG(by_name.st_mode) && by_name.st_size == 3);
    CHECK(by_name.st_dev == by_fd.st_dev && by_name.st_ino == by_fd.st_ino && by_fd.st_size == 3);
    CHECK(close(fd) == 0);
    CHECK(stat(".", &by_name) == 0 && S_ISDIR(by_name.st_mode));
    CHECK(!opendir("file") && errno == ENOTDIR);
    CHECK(chdir("file") == -1 && errno == ENOTDIR);
    CHECK(fstat(-1, &by_fd) == -1 && errno == EBADF);
    CHECK(rename("file", same(argv[1], "/data") ? "/shared/moved" : "/data/moved") == -1 && errno == EXDEV);
    CHECK(chdir("..") == 0 && rmdir("dir-test") == -1 && errno == ENOTEMPTY);
    CHECK(unlink("dir-test/file") == 0 && rmdir("dir-test") == 0);
    CHECK(!opendir("dir-test") && errno == ENOENT);
    CHECK(mkdir("/bin/test-dir", 0755) == -1 && errno == EROFS);
    return 0;
}
