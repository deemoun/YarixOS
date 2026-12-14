/* Report free-memory changes while the same child holds clean and dirty pages. */
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static long now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000000L + t.tv_nsec / 1000;
}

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

int main(void) {
    enum { bytes = 1024 * 1024 };
    volatile unsigned char *data = malloc(bytes);
    int go[2], ready[2], status;
    if (!data || pipe(go) || pipe(ready)) return 5;
    for (int i = 0; i < bytes; i += 4096) data[i] = 42;
    free_kib();
    long initial = free_kib(), start = now();
    pid_t pid = fork();
    if (pid < 0) return 6;
    char c;
    if (!pid) {
        long t = now();
        close(go[1]);
        for (int i = 0; i < bytes; i += 4096) if (data[i] != 42) _exit(7);
        if (write(ready[1], &t, sizeof t) != sizeof t || read(go[0], &c, 1) != 1) _exit(8);
        for (int i = 0; i < bytes; i += 4096) data[i] = 43;
        if (write(ready[1], "d", 1) != 1 || read(go[0], &c, 1) != 1) _exit(9);
        _exit(0);
    }
    close(ready[1]);
    long end;
    if (read(ready[0], &end, sizeof end) != sizeof end) return 10;
    long clean = free_kib();
    if (write(go[1], "g", 1) != 1 || read(ready[0], &c, 1) != 1) return 11;
    long dirty = free_kib();
    if (write(go[1], "g", 1) != 1 || waitpid(pid, &status, 0) != pid || status) return 12;
    for (int i = 0; i < bytes; i += 4096) if (data[i] != 42) return 13;
    printf("fork_us=%ld clean_cost_kib=%ld dirty_extra_kib=%ld\n", end-start, initial-clean, clean-dirty);
    return 0;
}
