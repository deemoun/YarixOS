#pragma once
#define RTLD_GLOBAL 256
#define RTLD_DEFAULT ((void *)0)
#define RTLD_LOCAL 0
#define RTLD_LAZY 1
#define RTLD_NOW 2
#define RTLD_NOLOAD 4
#ifdef __cplusplus
extern "C" {
#endif
void *dlopen(const char *, int) __asm__("yarix_dlopen");
void *dlsym(void *, const char *) __asm__("yarix_dlsym");
int dlclose(void *) __asm__("yarix_dlclose");
char *dlerror(void) __asm__("yarix_dlerror");
#ifdef __cplusplus
}
#endif
