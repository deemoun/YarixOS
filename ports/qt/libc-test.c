#include <setjmp.h>
#include <stdio.h>
#include <stdlib.h>
#include <stdarg.h>
#include <string.h>
#include <wchar.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>
#include <errno.h>
#include <stdint.h>
#include <spawn.h>
#include <poll.h>
#include <sys/wait.h>

static int format(char **buffer, const char *fmt, ...) {
    va_list args;
    va_start(args, fmt);
    int result = vasprintf(buffer, fmt, args);
    va_end(args);
    return result;
}

int main(void) {
    char *end, *text;
    if (strtod(" -0x1.8p1!", &end) != -3.0 || *end != '!') return 1;
    if (strtold("0.125x", &end) != 0.125L || *end != 'x') return 2;
    long double number;
    int integer;
    if (sscanf("51 -1.25", "%d %Lf", &integer, &number) != 2 ||
        number != -1.25L || integer != 51) return 3;
    if (format(&text, "item-%d", integer) != 7 || strcmp(text, "item-51")) return 4;
    free(text);
    mbstate_t state = {0};
    wchar_t wc;
    if (mbrtowc(&wc, "\xf0\x9f", 2, &state) != (size_t)-2 ||
        mbrtowc(&wc, "\x8e\xb5", 2, &state) != 2 || wc != 0x1f3b5) return 5;
    char bytes[4];
    if (wcrtomb(bytes, wc, &state) != 4 || memcmp(bytes, "\xf0\x9f\x8e\xb5", 4)) return 6;
    int ends[2];
    if (pipe(ends) || fcntl(ends[0], F_SETFL, O_NONBLOCK)) return 7;
    int duplicate = fcntl(ends[0], F_DUPFD_CLOEXEC, 10);
    if (duplicate < 10 || !(fcntl(duplicate, F_GETFL) & O_NONBLOCK) ||
        !(fcntl(duplicate, F_GETFD) & FD_CLOEXEC)) return 8;
    if (read(duplicate, bytes, 1) != -1 || errno != EAGAIN) return 9;
    if (write(ends[1], "X", 1) != 1 || read(duplicate, bytes, 1) != 1 || bytes[0] != 'X') return 10;
    close(duplicate);
    close(ends[0]);
    close(ends[1]);
    /* The guest acceptance harness supplies a private, freshly formatted disk. */
    const char *path = "/data/libc-test.txt", *temp = "/data/libc-test.tmp";
    FILE *file = fopen(path, "wb");
    if (!file || fputs("draft", file) < 0 || fclose(file)) return 11;
    file = fopen(path, "rb");
    if (!file || fread(bytes, 1, 4, file) != 4 || memcmp(bytes, "draf", 4) || fclose(file)) return 12;
    file = fopen(temp, "wb");
    if (!file || fputs("edited", file) < 0 || fflush(file) ||
        fsync(fileno(file)) || fclose(file) || rename(temp, path)) return 13;
    char saved[7] = {0};
    file = fopen(path, "rb");
    if (!file || fread(saved, 1, sizeof(saved), file) != 6 ||
        strcmp(saved, "edited") || fclose(file)) return 14;
    struct stat info;
    if (lstat(path, &info) || !S_ISREG(info.st_mode) || info.st_size != 6) return 15;
    if (access(path, R_OK | W_OK) || chmod(path, info.st_mode) ||
        chmod(path, info.st_mode ^ 0100) != -1 || errno != ENOTSUP) return 25;
    if (readlink(path, saved, sizeof(saved)) != -1 || errno != EINVAL) return 16;
    char *canonical = realpath("/data/../data/./libc-test.txt", NULL);
    if (!canonical || strcmp(canonical, path)) return 20;
    free(canonical);
    if (realpath("/data/libc-test.txt/..", NULL) || errno != ENOTDIR) return 21;
    if (truncate(path, 1) || !(file = fopen(path, "rb"))) return 17;
    if (fgetc(file) != 'e' || fgetc(file) != EOF || fclose(file) || remove(path)) return 18;
    if (readlink(path, saved, sizeof(saved)) != -1 || errno != ENOENT) return 19;
    if (setenv("YARIX_QT_TEST", "one", 1) || setenv("YARIX_QT_TEST", "two", 0) ||
        strcmp(getenv("YARIX_QT_TEST"), "one") || setenv("YARIX_QT_TEST", "two", 1) ||
        strcmp(getenv("YARIX_QT_TEST"), "two") || unsetenv("YARIX_QT_TEST") ||
        getenv("YARIX_QT_TEST") != NULL) return 22;
    char hostname[16];
    if (gethostname(hostname, sizeof(hostname)) || strcmp(hostname, "yarix") ||
        !gethostname(hostname, 2) || errno != ENAMETOOLONG) return 23;
    if (sysconf(_SC_NPROCESSORS_ONLN) < 1 || sysconf(_SC_PAGESIZE) != getpagesize()) return 24;
    char *args[] = {"sh", "-c", "exit 7", NULL};
    pid_t child;
    if (posix_spawn(&child, "/bin/sh", NULL, NULL, args, environ)) return 26;
    struct pollfd exited = { .fd = yarix_child_fd(child), .events = POLLIN };
    int status;
    if (exited.fd < 0 || poll(&exited, 1, 5000) != 1 || !(exited.revents & POLLIN) ||
        waitpid(child, &status, 0) != child || WEXITSTATUS(status) != 7 ||
        poll(&exited, 1, 0) != 1 || close(exited.fd)) return 27;
    unsigned char *aligned = aligned_alloc(256, 512);
    if (!aligned || ((uintptr_t)aligned & 255)) return 28;
    aligned[511] = 41;
    aligned = realloc(aligned, 1024);
    if (!aligned || ((uintptr_t)aligned & 255) || aligned[511] != 41) return 29;
    free(aligned);
    jmp_buf resume;
    int jump = setjmp(resume);
    if (jump == 0) longjmp(resume, 37);
    if (jump != 37) return 30;
    puts("qt runtime passed");
    return 0;
}
