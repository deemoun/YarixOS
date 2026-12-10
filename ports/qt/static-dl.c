/* YarixOS Qt plugins are registered at static link time. */
#include <stddef.h>
static _Thread_local const char *error;
void *dlopen(const char *path, int flags) {
    (void)path; (void)flags;
    error = "Dynamic loading is unavailable in static YarixOS applications";
    return NULL;
}
void *dlsym(void *handle, const char *symbol) {
    (void)handle; (void)symbol;
    error = "No dynamic symbol table";
    return NULL;
}
int dlclose(void *handle) {
    (void)handle;
    error = "Invalid dynamic library handle";
    return -1;
}
char *dlerror(void) {
    const char *message = error;
    error = NULL;
    return (char *)message;
}
