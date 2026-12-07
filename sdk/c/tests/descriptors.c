#include <errno.h>
#include <fcntl.h>
#include <unistd.h>

#define CHECK(expr) do { if (!(expr)) return __LINE__; } while (0)

int main(void) {
    int fd = open("fd-test", O_RDWR | O_CREAT | O_EXCL, 0644);
    CHECK(fd >= 3);
    CHECK(write(fd, "abc", 3) == 3);
    CHECK(lseek(fd, 0, SEEK_SET) == 0);
    int alias = dup(fd);
    CHECK(alias >= 0 && alias != fd);
    char c;
    CHECK(read(alias, &c, 1) == 1 && c == 'a');
    CHECK(read(fd, &c, 1) == 1 && c == 'b');
    CHECK(dup2(-1, alias) == -1 && errno == EBADF);
    CHECK(dup2(alias, alias) == alias);
    CHECK(close(fd) == 0);
    CHECK(read(alias, &c, 1) == 1 && c == 'c');
    CHECK(read(alias, &c, 1) == 0);
    CHECK(close(alias) == 0);
    CHECK(close(alias) == -1 && errno == EBADF);
    fd = open("fd-test", O_RDONLY);
    CHECK(fd >= 0);
    CHECK(write(fd, "x", 1) == -1 && errno == EBADF);
    CHECK(open("/bin/sh", O_WRONLY) == -1 && errno == EROFS);
    CHECK(open("absent", O_RDONLY) == -1 && errno == ENOENT);
    CHECK(dup2(fd, STDIN_FILENO) == STDIN_FILENO);
    CHECK(close(fd) == 0 && read(STDIN_FILENO, &c, 1) == 1 && c == 'a');
    CHECK(write(STDERR_FILENO, "stderr\n", 7) == 7);
    return 0;
}
