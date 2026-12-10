#include <string.h>
#include <stdlib.h>
#include <limits.h>
#include <errno.h>

size_t strlen(const char *s) { const char *p = s; while (*p) p++; return p - s; }

int strncmp(const char *a, const char *b, size_t n) {
    while (n--) {
        int d = (unsigned char)*a - (unsigned char)*b;
        if (d || !*a) return d;
        ++a; ++b;
    }
    return 0;
}
int strcmp(const char *a, const char *b) { return strncmp(a, b, (size_t)-1); }
char *strcpy(char *dst, const char *src) {
    char *p = dst;
    while ((*p++ = *src++)) {}
    return dst;
}

extern char **environ;
char *getenv(const char *key) {
    size_t n = 0;
    while (key[n] && key[n] != '=') ++n;
    if (!n || key[n]) return NULL;
    for (char **p = environ; p && *p; ++p)
        if (!strncmp(*p, key, n) && (*p)[n] == '=') return *p + n + 1;
    return NULL;
}

static int digit(unsigned char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'A' && c <= 'Z') return c - 'A' + 10;
    if (c >= 'a' && c <= 'z') return c - 'a' + 10;
    return 36;
}
static unsigned long number(const char *s, char **end, int base, int signed_result) {
    const char *p = s;
    if (end) *end = (char *)s;
    if (base && (base < 2 || base > 36)) { errno = EINVAL; return 0; }
    while (*p == ' ' || (*p >= '\t' && *p <= '\r')) ++p;
    int neg = *p == '-';
    if (neg || *p == '+') ++p;
    if ((!base || base == 16) && p[0] == '0' && (p[1] == 'x' || p[1] == 'X') && digit(p[2]) < 16) {
        base = 16; p += 2;
    }
    if (!base) base = *p == '0' ? 8 : 10;
    const char *first = p;
    unsigned long limit = signed_result ? (unsigned long)LONG_MAX + neg : ULONG_MAX;
    unsigned long value = 0;
    int overflow = 0;
    for (int d; (d = digit(*p)) < base; ++p) {
        if (value > (limit - d) / base) overflow = 1;
        else value = value * base + d;
    }
    if (p == first) return 0;
    if (end) *end = (char *)p;
    if (overflow) { errno = ERANGE; return signed_result && neg ? 0UL-limit : limit; }
    return neg ? 0UL-value : value;
}
long strtol(const char *s, char **end, int base) { return (long)number(s, end, base, 1); }
unsigned long strtoul(const char *s, char **end, int base) { return number(s, end, base, 0); }
