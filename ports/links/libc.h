#include <stddef.h>
#include <stdint.h>
void *memset(void *, int, size_t);
void *memcpy(void *, const void *, size_t);
void *memmove(void *, const void *, size_t);
void *memchr(const void *,int,size_t);
int memcmp(const void *, const void *, size_t);
size_t strlen(const char *);
char *strcat(char *, const char *), *strchr(const char *,int), *strrchr(const char *,int), *strstr(const char *,const char *), *strncpy(char *,const char *,size_t);
int strcasecmp(const char *,const char *), strncasecmp(const char *,const char *,size_t), atoi(const char *);
void qsort(void *,size_t,size_t,int (*)(const void *,const void *));
