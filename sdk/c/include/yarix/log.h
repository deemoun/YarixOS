#pragma once
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
/* Write a diagnostic to the guest debug console, including for desktop launches. */
void yarix_debug_write(const char *bytes, size_t len);
#ifdef __cplusplus
}
#endif
