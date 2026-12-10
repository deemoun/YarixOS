/* Clang's emulated TLS ABI for static native executables. The guest thread
   pointer belongs to the Rust runtime. pthread keys supply object lifetimes. */
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

struct Descriptor {
    size_t size, alignment;
    uintptr_t reserved;
    const void *initial;
};
struct Value {
    const struct Descriptor *descriptor;
    void *storage;
    struct Value *next;
};
struct Destructor {
    void (*call)(void *);
    void *argument;
    struct Destructor *next;
};
struct State {
    struct Value *values;
    struct Destructor *destructors;
};
static pthread_once_t once = PTHREAD_ONCE_INIT;
static pthread_key_t key;
static void destroy(void *raw) {
    struct State *state = raw;
    /* A destructor may access a TLS object or register another destructor. */
    if (pthread_setspecific(key, state)) abort();
    while (state->destructors) {
        struct Destructor *node = state->destructors;
        state->destructors = node->next;
        node->call(node->argument);
        free(node);
    }
    while (state->values) {
        struct Value *node = state->values;
        state->values = node->next;
        free(node->storage);
        free(node);
    }
    if (pthread_setspecific(key, NULL)) abort();
    free(state);
}
static void create_key(void) {
    if (pthread_key_create(&key, destroy)) abort();
}
static struct State *get_state(void) {
    pthread_once(&once, create_key);
    struct State *state = pthread_getspecific(key);
    if (!state) {
        state = calloc(1, sizeof *state);
        if (!state || pthread_setspecific(key, state)) abort();
    }
    return state;
}
void *__emutls_get_address(const struct Descriptor *descriptor) {
    struct State *state = get_state();
    for (struct Value *node = state->values; node; node = node->next)
        if (node->descriptor == descriptor) return node->storage;
    size_t align = descriptor->alignment;
    if (!align || descriptor->size > SIZE_MAX - (align - 1)) abort();
    size_t rounded = (descriptor->size + align - 1) & ~(align - 1);
    struct Value *node = malloc(sizeof *node);
    void *storage = aligned_alloc(align, rounded);
    if (!node || !storage) abort();
    if (descriptor->initial) memcpy(storage, descriptor->initial, descriptor->size);
    else memset(storage, 0, descriptor->size);
    *node = (struct Value){descriptor, storage, state->values};
    state->values = node;
    return storage;
}
int __cxa_thread_atexit(void (*call)(void *), void *argument, void *dso) {
    (void)dso;
    struct State *state = get_state();
    struct Destructor *node = malloc(sizeof *node);
    if (!node) return -1;
    *node = (struct Destructor){call, argument, state->destructors};
    state->destructors = node;
    return 0;
}
void yarix_finish_main_tls(void) {
    pthread_once(&once, create_key);
    void *state = pthread_getspecific(key);
    if (state) destroy(state);
}
