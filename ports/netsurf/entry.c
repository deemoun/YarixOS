int parse_document(void);
int main(void) { return parse_document(); }

#include <stddef.h>
#include <stdlib.h>
#include <string.h>

int tolower(int c) { return c >= 'A' && c <= 'Z' ? c + ('a' - 'A') : c; }
int strncasecmp(const char *a, const char *b, size_t n) {
    while (n--) {
        int x = tolower((unsigned char)*a++), y = tolower((unsigned char)*b++);
        if (x != y || !x) return x - y;
    }
    return 0;
}
char *strdup(const char *s) {
    size_t len = strlen(s) + 1;
    char *copy = malloc(len);
    return copy ? memcpy(copy, s, len) : NULL;
}
char *strncpy(char *dst, const char *src, size_t n) {
    size_t i = 0;
    while (i < n && src[i]) { dst[i] = src[i]; ++i; }
    memset(dst+i, 0, n-i);
    return dst;
}
void *bsearch(const void *key, const void *base, size_t count, size_t width,
              int (*cmp)(const void *, const void *)) {
    const char *start = base;
    while (count) {
        size_t mid = count / 2;
        const char *entry = start + mid * width;
        int result = cmp(key, entry);
        if (!result) return (void *)entry;
        if (result < 0) count = mid;
        else { start = entry + width; count -= mid + 1; }
    }
    return NULL;
}
