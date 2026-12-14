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

/* The two guest ABIs are LP64. */
long long strtoll(const char *s, char **end, int base) { return strtol(s, end, base); }
unsigned long long strtoull(const char *s, char **end, int base) { return strtoul(s, end, base); }

ldiv_t ldiv(long numerator, long denominator) {
    return (ldiv_t){numerator / denominator, numerator % denominator};
}

lldiv_t lldiv(long long numerator, long long denominator) {
    return (lldiv_t){numerator / denominator, numerator % denominator};
}

void *memchr(const void *src, int value, size_t count) {
    const unsigned char *bytes = src;
    for (size_t i = 0; i < count; ++i)
        if (bytes[i] == (unsigned char)value) return (void *)(bytes + i);
    return NULL;
}

char *strerror(int number) {
    switch (number) {
    case 0: return "Success";
    case ENOENT: return "No such file or directory";
    case EIO: return "Input/output error";
    case EBADF: return "Bad file descriptor";
    case EAGAIN: return "Resource temporarily unavailable";
    case ENOMEM: return "Cannot allocate memory";
    case EACCES: return "Permission denied";
    case EFAULT: return "Bad address";
    case EBUSY: return "Resource busy";
    case EEXIST: return "File exists";
    case ENOTDIR: return "Not a directory";
    case EISDIR: return "Is a directory";
    case EINVAL: return "Invalid argument";
    case EMFILE: return "Too many open files";
    case ENOSPC: return "No space left on device";
    case ESPIPE: return "Illegal seek";
    case EROFS: return "Read-only file system";
    case EPIPE: return "Broken pipe";
    case ENAMETOOLONG: return "File name too long";
    case EOVERFLOW: return "Value too large to be stored in data type";
    case EXDEV: return "Cross-device link";
    case ERANGE: return "Result too large";
    case ENOTEMPTY: return "Directory not empty";
    case EINTR: return "Interrupted system call";
    case E2BIG: return "Argument list too long";
    case ENOEXEC: return "Exec format error";
    case ECHILD: return "No child processes";
    case ENOTTY: return "Inappropriate ioctl for device";
    case ENOTSUP: return "Operation not supported";
    default: return "Unknown error";
    }
}

/* The startup vector belongs to the runtime. Keep one replacement allocation
 * and publish only after copying, including when value aliases getenv(). As
 * with POSIX setenv, callers must serialize environment modifications. */
static char **owned_env;
static int edit_env(const char *key, const char *value, int replace) {
    if (!key || !*key || strchr(key, '=')) { errno = EINVAL; return -1; }
    if (!replace && getenv(key)) return 0;
    if (!value && !getenv(key)) return 0;
    size_t n = strlen(key), count = 0, bytes = 0;
    for (char **p = environ; p && *p; ++p) {
        if (!strncmp(*p, key, n) && (*p)[n] == '=') continue;
        if (__builtin_add_overflow(bytes, strlen(*p) + 1, &bytes)) goto oom;
        ++count;
    }
    size_t len = value ? strlen(value) : 0;
    if (value && __builtin_add_overflow(bytes, n + len + 2, &bytes)) goto oom;
    size_t slots = count + (value != NULL) + 1;
    if (slots > ((size_t)-1 - bytes) / sizeof(char *)) goto oom;
    char **next = malloc(slots * sizeof(char *) + bytes);
    if (!next) goto oom;
    char *out = (char *)(next + slots);
    size_t i = 0;
    for (char **p = environ; p && *p; ++p) {
        if (!strncmp(*p, key, n) && (*p)[n] == '=') continue;
        size_t size = strlen(*p) + 1;
        next[i++] = memcpy(out, *p, size);
        out += size;
    }
    if (value) {
        next[i++] = memcpy(out, key, n);
        out[n] = '=';
        memcpy(out + n + 1, value, len + 1);
    }
    next[i] = NULL;
    environ = next;
    free(owned_env);
    owned_env = next;
    return 0;
oom:
    errno = ENOMEM;
    return -1;
}
int setenv(const char *key, const char *value, int replace) {
    if (!value) { errno = EINVAL; return -1; }
    return edit_env(key, value, replace);
}
int unsetenv(const char *key) { return edit_env(key, NULL, 1); }
