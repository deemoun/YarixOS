#include <sys/stat.h>
#include <dirent.h>
#include <sys/file.h>
#include <fcntl.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <locale.h>
#include <wchar.h>
#include <wctype.h>
#include <stdlib.h>

#define CHECK(expr)                                                                                \
    do {                                                                                           \
        if (!(expr)) {                                                                             \
            printf("compatcheck line %d errno %d\n", __LINE__, errno);                             \
            return 1;                                                                              \
        }                                                                                          \
    } while (0)

int main(void) {
    mode_t saved = umask(0027);
    CHECK(mkdir("directory", 0777) == 0);
    struct stat s, t;
    CHECK(!stat("directory", &s) && (s.st_mode & 0777) == 0750);
    int fd = open("directory/файл", O_RDWR | O_CREAT | O_EXCL, 0666);
    CHECK(fd >= 0 && write(fd, "abc", 3) == 3);
    CHECK(!fstat(fd, &s) && s.st_size == 3 && (s.st_mode & 0777) == 0640);
    CHECK(s.st_uid == getuid() && s.st_mtim.tv_sec == s.st_mtime && s.st_mtim.tv_nsec < 1000000000);
    struct timespec stamp[2] = {{0, UTIME_OMIT}, {123456789, 123456789}};
    CHECK(!futimens(fd, stamp) && !fstat(fd, &t));
    CHECK(t.st_mtim.tv_sec == stamp[1].tv_sec && t.st_mtim.tv_nsec == stamp[1].tv_nsec);
    CHECK(!fchmod(fd, 0600) && !stat("directory/файл", &t) && (t.st_mode & 0777) == 0600);
    CHECK(!chmod("directory/файл", 0644));
    CHECK(!chown("directory/файл", getuid(), (gid_t)-1));
    CHECK(link("directory/файл", "directory/alias") == 0);
    CHECK(!stat("directory/alias", &t) && t.st_ino == s.st_ino && t.st_nlink == 2);
    CHECK(!symlink("файл", "directory/soft"));
    CHECK(!lstat("directory/soft", &t) && S_ISLNK(t.st_mode) && t.st_ino != s.st_ino);
    CHECK(!stat("directory/soft", &t) && t.st_ino == s.st_ino);
    DIR *dir = opendir("directory");
    CHECK(dir);
    int count = 0;
    while (readdir(dir))
        count++;
    CHECK(count >= 3);
    rewinddir(dir);
    while (readdir(dir))
        count--;
    CHECK(count == 0 && !closedir(dir));
    char buf[16] = {0};
    CHECK(readlink("directory/soft", buf, 3) == 3 && !memcmp(buf, "файл", 3));
    int second = open("directory/alias", O_RDWR), alias = dup(fd);
    CHECK(second >= 0 && alias >= 0 && !flock(fd, LOCK_EX | LOCK_NB));
    CHECK(!close(fd));
    CHECK(flock(second, LOCK_SH | LOCK_NB) == -1 && errno == EAGAIN);
    CHECK(!flock(alias, LOCK_SH | LOCK_NB));
    CHECK(!flock(second, LOCK_SH | LOCK_NB));
    CHECK(!close(alias) && !flock(second, LOCK_EX | LOCK_NB));
    CHECK(!flock(second, LOCK_UN) && !close(second));
    CHECK(!unlink("directory/файл") && !lstat("directory/soft", &t) && S_ISLNK(t.st_mode));
    CHECK(!unlink("directory/soft") && !unlink("directory/alias") && !rmdir("directory"));
    umask(saved);
    puts("metadata PASS");
    CHECK(setlocale(LC_ALL, "C.UTF-8"));
    mbstate_t state = {0};
    wchar_t wc;
    CHECK(mbrtowc(&wc, "\xf0\x9f", 2, &state) == (size_t)-2);
    CHECK(mbrtowc(&wc, "\x8e\xb5", 2, &state) == 2 && wc == 0x1f3b5);
    CHECK(wcrtomb(buf, wc, &state) == 4 && !memcmp(buf, "🎵", 4));
    CHECK(mbrtowc(&wc, "\xc0\x80", 2, &state) == (size_t)-1);
    CHECK(iswalpha(0x416) && towlower(0x416) == 0x436 && towupper(0x436) == 0x416);
    CHECK(wcwidth(0x301) == 0 && wcwidth(0x4e2d) == 2 && wcwidth(0x436) == 1);
    CHECK(wcswidth(L"e\u0301中Ж", 4) == 4);
    puts("unicode PASS");
    return 0;
}
