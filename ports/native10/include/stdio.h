#pragma once
#include_next <stdio.h>
// Lua reopens the input file in binary mode after identifying a bytecode chunk.
static inline FILE *freopen(const char *path, const char *mode, FILE *old) {
    fclose(old);
    return fopen(path, mode);
}
