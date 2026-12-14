#include <time.h>
#include <stdio.h>
#include <stdlib.h>
#include <spawn.h>
#include <sys/wait.h>
#include <unistd.h>

static long now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000000L + t.tv_nsec / 1000;
}

int main(int argc, char **argv) {
    long start = now();
    if (argc == 2)
        return write(atoi(argv[1]), &start, sizeof start) != sizeof start;
    int f[2], status;
    if (pipe(f)) return 1;
    char fd[16];
    snprintf(fd, sizeof fd, "%d", f[1]);
    char *args[] = {argv[0], fd, NULL};
    long times[21];
    for (int i = 0; i < 21; ++i) {
        pid_t child;
        long begin = now(), end;
        if (posix_spawn(&child, argv[0], NULL, NULL, args, environ) ||
            waitpid(child, &status, 0) != child || status ||
            read(f[0], &end, sizeof end) != sizeof end) return 2;
        int j = i;
        while (j && times[j-1] > end - begin) {
            times[j] = times[j-1];
            j--;
        }
        times[j] = end - begin;
    }
    printf("median_us=%ld\n", times[10]);
    return 0;
}
