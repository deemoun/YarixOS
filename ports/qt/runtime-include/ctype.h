#pragma once
#include_next <ctype.h>
/* YarixOS currently supplies C and UTF-8 locales with identical byte classification. */
struct __locale_struct;
#define YARIX_CTYPE_L(name) static inline int name##_l(int c, struct __locale_struct *loc) { (void)loc; return name(c); }
YARIX_CTYPE_L(isalnum)
YARIX_CTYPE_L(isalpha)
YARIX_CTYPE_L(isblank)
YARIX_CTYPE_L(iscntrl)
YARIX_CTYPE_L(isdigit)
YARIX_CTYPE_L(isgraph)
YARIX_CTYPE_L(islower)
YARIX_CTYPE_L(isprint)
YARIX_CTYPE_L(ispunct)
YARIX_CTYPE_L(isspace)
YARIX_CTYPE_L(isupper)
YARIX_CTYPE_L(isxdigit)
YARIX_CTYPE_L(tolower)
YARIX_CTYPE_L(toupper)
#undef YARIX_CTYPE_L
