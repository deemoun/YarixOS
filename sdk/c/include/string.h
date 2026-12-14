#pragma once
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
#ifdef __YARIXOS__
char *strcat(char *, const char *);
size_t strlcat(char *, const char *, size_t);
char *strsep(char **, const char *);
size_t strlcpy(char *, const char *, size_t);
char *strncpy(char *, const char *, size_t);
char *strchr(const char *, int);
char *strrchr(const char *, int);
char *strstr(const char *, const char *);
char *strncat(char *, const char *, size_t);
int strcasecmp(const char *, const char *);
int strncasecmp(const char *, const char *, size_t);
int strcoll(const char *, const char *);
char *strtok(char *, const char *);
#endif
size_t strnlen(const char *, size_t);
char *strdup(const char *);
char *strndup(const char *, size_t);
char *strtok_r(char *, const char *, char **);
size_t strspn(const char *, const char *);
size_t strcspn(const char *, const char *);
char *strpbrk(const char *, const char *);
int strcmp(const char *, const char *);
int strncmp(const char *, const char *, size_t);
char *strcpy(char *, const char *);
size_t strlen(const char *);
void *memmove(void *, const void *, size_t);
void *memset(void *, int, size_t);
int memcmp(const void *, const void *, size_t);
char *strerror(int);
void *memchr(const void *, int, size_t);
void *memcpy(void *, const void *, size_t);
#ifdef __cplusplus
}
#endif
