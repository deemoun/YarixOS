/* Only the C and C.UTF-8 locale tables ship with the guest. Their collation,
 * calendar and numeric categories are identical. */
#include "locale_impl.h"
#include <errno.h>
#include <stdatomic.h>
#include <string.h>

static _Atomic(locale_t) process_locale = UTF8_LOCALE;
static _Thread_local locale_t thread_locale;
locale_t yarix_current_locale(void) {
    return thread_locale ? thread_locale : atomic_load(&process_locale);
}
static locale_t lookup(const char *name) {
    if (!*name || !strcmp(name, "C.UTF-8") || !strcmp(name, "C.utf8")) return UTF8_LOCALE;
    if (!strcmp(name, "C") || !strcmp(name, "POSIX")) return C_LOCALE;
    return NULL;
}
char *setlocale(int category, const char *name) {
    if ((unsigned)category > LC_ALL) return NULL;
    if (name) {
        locale_t loc = lookup(name);
        if (!loc) return NULL;
        if (category == LC_ALL || category == LC_CTYPE) atomic_store(&process_locale, loc);
    }
    if (category != LC_ALL && category != LC_CTYPE) return "C";
    return atomic_load(&process_locale) == UTF8_LOCALE ? "C.UTF-8" : "C";
}
locale_t newlocale(int mask, const char *name, locale_t base) {
    if (!name || (mask & ~LC_ALL_MASK)) { errno = EINVAL; return NULL; }
    locale_t loc = lookup(name);
    if (!loc) { errno = ENOENT; return NULL; }
    return mask & LC_CTYPE_MASK ? loc : (base ? base : C_LOCALE);
}
void freelocale(locale_t loc) { (void)loc; } /* Both locale objects have static storage. */
locale_t uselocale(locale_t loc) {
    locale_t old = thread_locale ? thread_locale : LC_GLOBAL_LOCALE;
    if (loc) thread_locale = loc == LC_GLOBAL_LOCALE ? NULL : loc;
    return old;
}
