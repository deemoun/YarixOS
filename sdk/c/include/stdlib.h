#pragma once
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
_Noreturn void exit(int);
#ifdef __YARIXOS__
#define RAND_MAX 2147483647
int posix_openpt(int);
int grantpt(int);
int unlockpt(int);
char *ptsname(int);
int ptsname_r(int, char *, size_t);
int rand(void);
void srand(unsigned);
int mkstemp(char *);
int mkstemps(char *, int);
int setenv(const char *, const char *, int);
int unsetenv(const char *);
#define MB_CUR_MAX 4
int wctomb(char *, wchar_t);
size_t mbstowcs(wchar_t *, const char *, size_t);
size_t wcstombs(char *, const wchar_t *, size_t);
#define EXIT_SUCCESS 0
#define EXIT_FAILURE 1
_Noreturn void abort(void);
int mbtowc(wchar_t *, const char *, size_t);
struct __locale_struct;
void *bsearch(const void *, const void *, size_t, size_t, int (*)(const void *, const void *));
void qsort(void *, size_t, size_t, int (*)(const void *, const void *));
int abs(int);
int atoi(const char *);
long long strtoll(const char *, char **, int);
unsigned long long strtoull(const char *, char **, int);
double atof(const char *);
float strtof(const char *, char **);
double strtod(const char *, char **);
long double strtold(const char *, char **);
float strtof_l(const char *, char **, struct __locale_struct *);
double strtod_l(const char *, char **, struct __locale_struct *);
long double strtold_l(const char *, char **, struct __locale_struct *);
#endif
char *realpath(const char *, char *);
char *getenv(const char *);
long strtol(const char *, char **, int);
unsigned long strtoul(const char *, char **, int);
int posix_memalign(void **, size_t, size_t);
void *aligned_alloc(size_t, size_t);
void *malloc(size_t);
void *calloc(size_t, size_t);
void *realloc(void *, size_t);
void *reallocarray(void *, size_t, size_t);
void free(void *);
typedef struct { long quot, rem; } ldiv_t;
typedef struct { long long quot, rem; } lldiv_t;
ldiv_t ldiv(long, long);
lldiv_t lldiv(long long, long long);
#ifdef __cplusplus
}
#endif

#ifdef __cplusplus
extern "C" {
#endif
long labs(long);
#ifdef __cplusplus
}
#endif
