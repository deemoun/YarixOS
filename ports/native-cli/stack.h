// Nested upstream buffers otherwise exhaust the 256 KiB guest stack.
#include <libpkgconf/libpkgconf.h>
#undef PKGCONF_BUFSIZE
#define PKGCONF_BUFSIZE 16384
