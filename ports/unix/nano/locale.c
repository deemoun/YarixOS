#include <stddef.h>
#include <stdlib.h>
#include <ctype.h>
#include <string.h>
#include <errno.h>
#include <sys/types.h>
#include <pwd.h>
#include <wctype.h>
#include <wchar.h>
#include <langinfo.h>
char *strcasestr(const char *s, const char *q) {
    for (;; s++) {
        size_t i = 0;
        while (q[i] && tolower((unsigned char)s[i]) == tolower((unsigned char)q[i]))
            i++;
        if (!q[i])
            return (char *)s;
        if (!*s)
            return NULL;
    }
}
char *dirname(char *s) {
    if (!s || !*s)
        return ".";
    size_t n = strlen(s);
    while (n > 1 && s[n - 1] == '/')
        s[--n] = 0;
    char *p = strrchr(s, '/');
    if (!p)
        return ".";
    while (p > s && p[-1] == '/')
        p--;
    if (p == s)
        return "/";
    *p = 0;
    return s;
}
/* No passwd enumeration. nano still expands the current user's HOME. */
struct passwd *getpwuid(uid_t u) {
    errno = ENOTSUP;
    return NULL;
}
struct passwd *getpwent(void) {
    errno = ENOTSUP;
    return NULL;
}
void endpwent(void) {}
char *basename(char *s) {
    if (!s || !*s)
        return ".";
    size_t n = strlen(s);
    while (n > 1 && s[n - 1] == '/')
        s[--n] = 0;
    char *slash = strrchr(s, '/');
    return slash && slash[1] ? slash + 1 : s;
}
int getpwnam_r(const char *name, struct passwd *pwd, char *buf, size_t len, struct passwd **out) {
    *out = NULL;
    return ENOTSUP;
}
int getpwuid_r(uid_t uid, struct passwd *pwd, char *buf, size_t len, struct passwd **out) {
    *out = NULL;
    return ENOTSUP;
}
