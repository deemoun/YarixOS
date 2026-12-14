#undef assert
#ifdef NDEBUG
#define assert(expr) ((void)0)
#else
#include <stdio.h>
#include <stdlib.h>
#define assert(expr) ((expr) ? (void)0 : (void)(fprintf(stderr,"%s:%d: assertion failed: %s\n", __FILE__, __LINE__, #expr), abort()))
#endif
