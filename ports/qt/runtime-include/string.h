#pragma once
#include_next <string.h>
#ifdef __cplusplus
extern "C" {
#endif
int strerror_r(int, char *, size_t);
#ifdef __cplusplus
}
#endif
struct __locale_struct;
static inline int strcoll_l(const char *a, const char *b, struct __locale_struct *locale) {
    (void)locale;
    return strcmp(a, b);
}
static inline size_t strxfrm_l(char *dst, const char *src, size_t count, struct __locale_struct *locale) {
    (void)locale;
    size_t length = strlen(src);
    if (count) {
        size_t copied = length < count ? length + 1 : count;
        memcpy(dst, src, copied);
    }
    return length;
}
