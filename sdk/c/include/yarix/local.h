#pragma once
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
/* Connect a stream to a Linux abstract AF_UNIX address inside this guest.
   Pass the name bytes after the leading NUL. The resulting fd supports read,
   write, poll and close and is close-on-exec. */
int yarix_local_connect(const void *name, size_t len);
#ifdef __cplusplus
}
#endif
