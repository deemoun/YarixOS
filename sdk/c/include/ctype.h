#pragma once
static inline int isdigit(int c) { return c >= '0' && c <= '9'; }
static inline int isalnum(int c) {
    return isdigit(c) || (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z');
}
static inline int toupper(int c) { return c >= 'a' && c <= 'z' ? c - 'a' + 'A' : c; }
