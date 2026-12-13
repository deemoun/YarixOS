// Fixed work, two competing threads and periodic interactive wakeups.
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

static long micros(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000000L + t.tv_nsec / 1000;
}

static void *work(void *arg) {
    volatile unsigned long value = (unsigned long)arg;
    for (int i = 0; i < 24000000; ++i)
        value = value * 1664525 + 1013904223;
    return NULL;
}

int main(void) {
    long start = micros();
    for (int i = 0; i < 12; ++i) {
        volatile char *p = malloc(8 << 20);
        if (!p) return 1;
        for (int j = 0; j < (8 << 20); j += 4096) p[j] = i;
        free((void *)p);
    }
    long alloc = micros() - start;
#ifdef PRESSURE_STRESS
    pthread_t workers[8];
    start = micros();
    for (int i = 0; i < 8; ++i)
        if (pthread_create(&workers[i], NULL, work, NULL)) return 2;
#else
    pthread_t a, b;
    start = micros();
    if (pthread_create(&a, NULL, work, NULL) || pthread_create(&b, NULL, work, NULL)) return 2;
#endif
    long worst = 0, total = 0;
    for (int i = 0; i < 32; ++i) {
        long t = micros();
        struct timespec delay = {0, 10000000};
        if (nanosleep(&delay, NULL)) return 3;
        long lag = micros() - t - 10000;
        if (lag > worst) worst = lag;
        total += lag;
    }
#ifdef PRESSURE_STRESS
    for (int i = 0; i < 8; ++i)
        if (pthread_join(workers[i], NULL)) return 4;
#else
    if (pthread_join(a, NULL) || pthread_join(b, NULL)) return 4;
#endif
    printf("BENCH %ld %ld %ld %ld\n", alloc, total / 32, worst, micros() - start);
    return 0;
}
