#pragma once
#ifdef __cplusplus
extern "C" {
#endif
#include_next <string.h>
void *memcpy(void *, const void *, size_t);
void *memset(void *, int, size_t);
#ifdef __cplusplus
}
#endif
