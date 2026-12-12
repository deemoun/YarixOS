#pragma once
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
/* Connect a stream to a Linux abstract AF_UNIX address inside this guest.
   Pass the name bytes after the leading NUL. The resulting fd supports read,
   write, poll and close and is close-on-exec. */
/* Transfer a single file alongside a byte. A receive without a file returns -1 in file. */
int yarix_local_send_file(int socket, unsigned char byte, int file);
int yarix_local_receive(int socket, void *bytes, size_t capacity, int *file);
int yarix_file_path(int file, char *buffer, size_t capacity);
int yarix_local_connect(const void *name, size_t len);
#ifdef __cplusplus
}
#endif
