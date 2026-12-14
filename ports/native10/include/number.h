// Lua's default float format uses %g, unavailable in the tiny integer printf.
#include <stddef.h>
int yarix_format_number(char *, size_t, double);
#undef lua_number2str
#define lua_number2str(s, sz, n) yarix_format_number((s), (sz), (n))
