/* Native terminal control, cross-process file visibility and anonymous page faults. */
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>


static long free_kib(void) {
    char buf[512];
    int fd = open("/proc/meminfo", O_RDONLY);
    if (fd < 0) exit(2);
    int n = read(fd, buf, sizeof buf - 1);
    close(fd);
    if (n <= 0) exit(3);
    buf[n] = 0;
    char *line = strstr(buf, "MemFree:");
    if (!line) exit(4);
    return strtol(line + 8, NULL, 10);
}

#include <pty.h>
#include <sys/mman.h>
#include <errno.h>
#include <signal.h>

#define CHECK(expr) do { if (!(expr)) { printf("tty_vm failed line %d errno %d\n", __LINE__, errno); return 1; } } while (0)

#include <spawn.h>

int main(int argc, char **argv) {
    if (argc == 2) {
        int fd = open("/data/map-test", O_RDWR);
        char *view = mmap(NULL, 4096, 3, MAP_SHARED, fd, 0);
        CHECK(view != MAP_FAILED && view[1] == 'P');
        view[2] = 'C';
        _exit(0);
    }
    enum { size = 4 * 1024 * 1024 };
    free_kib();
    long before = free_kib();
    volatile char *zero = mmap(NULL, size, 3, MAP_PRIVATE | MAP_ANON, -1, 0);
    CHECK(zero != MAP_FAILED);
    long untouched = free_kib();
    for (int i = 0; i < size; i += 4096) {
        CHECK(zero[i] == 0);
        zero[i] = 1;
    }
    printf("anon KiB untouched %ld dirty %ld\n", before - untouched, untouched - free_kib());
    CHECK(!munmap((void *)zero, size));

    int image = open("/bin/ypkg", O_RDONLY);
    CHECK(image >= 0);
    enum { span = 512 * 1024 };
    before = free_kib();
    volatile unsigned char *view = mmap(NULL, span, 3, MAP_PRIVATE, image, 0);
    CHECK(view != MAP_FAILED);
    untouched = free_kib();
    CHECK(view[0] == 127);
    for (int i = 0; i < span; i += 4096) view[i] ^= 1;
    printf("image KiB untouched %ld dirty %ld\n", before - untouched, untouched - free_kib());
    unsigned char magic;
    CHECK(pread(image, &magic, 1, 0) == 1 && magic == 127 && view[0] == 126);
    CHECK(!munmap((void *)view, span) && !close(image));

    int fd = open("/data/map-test", O_CREAT | O_RDWR | O_TRUNC, 0600);
    CHECK(fd >= 0 && !ftruncate(fd, 4096));
    char *file = mmap(NULL, 4096, 3, MAP_SHARED, fd, 0);
    char *anon = mmap(NULL, 4096, 3, MAP_SHARED | MAP_ANON, -1, 0);
    CHECK(file != MAP_FAILED && anon != MAP_FAILED);
    int status;
    pid_t pid = fork();
    CHECK(pid >= 0);
    if (!pid) {
        file[0] = 'F';
        anon[0] = 'A';
        _exit(0);
    }
    CHECK(waitpid(pid, &status, 0) == pid && !status);
    CHECK(file[0] == 'F' && anon[0] == 'A');
    file[1] = 'P';
    char *args[] = {argv[0], "probe", NULL};
    CHECK(!posix_spawn(&pid, "/data/tty_vm", NULL, NULL, args, environ));
    CHECK(waitpid(pid, &status, 0) == pid && !status);
    CHECK(file[2] == 'C');
    CHECK(!msync(file, 4096, MS_SYNC));
    CHECK(!munmap(file, 4096) && !munmap(anon, 4096));
    char buf[8];
    CHECK(pread(fd, buf, 1, 0) == 1 && buf[0] == 'F');
    close(fd);
    unlink("/data/map-test");

    int m, s;
    CHECK(!openpty(&m, &s, NULL, NULL, NULL));
    struct termios t;
    CHECK(!tcgetattr(s, &t));
    t.c_lflag |= ICANON | ECHO;
    CHECK(!tcsetattr(s, TCSANOW, &t));
    CHECK(write(m, "xy\n", 3) == 3);
    CHECK(read(s, buf, sizeof buf) == 3 && !memcmp(buf, "xy\n", 3));
    close(s);
    close(m);
    struct winsize ws = { .ws_row = 33, .ws_col = 88 };
    t.c_lflag = ISIG;
    pid = forkpty(&m, NULL, &t, NULL);
    CHECK(pid >= 0);
    if (!pid) {
        if (tcsetpgrp(0, getpid())) _exit(5);
        if (read(0, buf, 1) != 1 || buf[0] != 'q') _exit(2);
        if (ioctl(0, TIOCGWINSZ, &ws) || ws.ws_row != 33) _exit(3);
        if (getsid(0) != getpid() || tcgetpgrp(0) != getpid()) _exit(4);
        _exit(0);
    }
    CHECK(tcgetsid(m) == pid && tcgetpgrp(m) == pid);
    CHECK(!ioctl(m, TIOCSWINSZ, &ws));
    CHECK(tcsetpgrp(m, getpgrp()) < 0);
    CHECK(write(m, "\032", 1) == 1);
    CHECK(waitpid(pid, &status, WUNTRACED) == pid && WIFSTOPPED(status));
    CHECK(!kill(pid, SIGCONT));
    CHECK(write(m, "q", 1) == 1);
    CHECK(waitpid(pid, &status, 0) == pid && !status);
    close(m);
    puts("tty_vm PASS");
    return 0;
}
