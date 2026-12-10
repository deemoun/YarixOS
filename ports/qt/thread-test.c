#include <pthread.h>
#include <stdint.h>
#include <stdio.h>

static pthread_key_t key;
struct Result {
    pthread_t actual;
    int callbacks;
};
static void cleanup(void *cookie) {
    struct Result *result = cookie;
    if (++result->callbacks == 1) pthread_setspecific(key, result);
}
static void *worker(void *cookie) {
    struct Result *result = cookie;
    result->actual = pthread_self();
    if (pthread_getspecific(key) || pthread_setspecific(key, result)) return NULL;
    return pthread_getspecific(key);
}

int main(void) {
    pthread_t child;
    pthread_attr_t attr;
    struct Result actual = {0};
    void *result;
    if (pthread_key_create(&key, cleanup) || pthread_setspecific(key, &child)) return 1;
    if (pthread_attr_init(&attr) ||
        pthread_attr_setstacksize(&attr, 131072) ||
        pthread_create(&child, &attr, worker, &actual) ||
        pthread_attr_destroy(&attr) || pthread_join(child, &result)) return 2;
    if (actual.actual != child || child == pthread_self() || result != &actual) return 3;
    if (actual.callbacks != 2 || pthread_getspecific(key) != &child || pthread_key_delete(key)) return 4;
    puts("worker joined");
    return 0;
}
