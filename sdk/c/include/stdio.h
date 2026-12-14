#pragma once
#include <stddef.h>
#include <stdarg.h>
#include <unistd.h>
#ifdef __cplusplus
extern "C" {
#endif
#define BUFSIZ 4096
#define EOF (-1)
typedef struct _IO_FILE FILE;
extern FILE *stdin, *stdout, *stderr;
FILE *fopen(const char *, const char *);
FILE *fdopen(int, const char *);
int fileno(FILE *);
int fflush(FILE *);
int fclose(FILE *);
int fseek(FILE *, long, int);
long ftell(FILE *);
void rewind(FILE *);
size_t fread(void *, size_t, size_t, FILE *);
size_t fwrite(const void *, size_t, size_t, FILE *);
int getc(FILE *);
int fgetc(FILE *);
int ungetc(int, FILE *);
void clearerr(FILE *);
int getchar(void);
int putchar(int);
int vprintf(const char *, va_list);
ssize_t getline(char **, size_t *, FILE *);
ssize_t getdelim(char **, size_t *, int, FILE *);
#define _IOFBF 0
#define _IOLBF 1
#define _IONBF 2
int setvbuf(FILE *, char *, int, size_t);
void setbuf(FILE *, char *);
int fputc(int, FILE *);
int putc(int, FILE *);
int puts(const char *);
int fputs(const char *, FILE *);
char *fgets(char *, int, FILE *);
int feof(FILE *);
int ferror(FILE *);
int vfprintf(FILE *, const char *, va_list);
int fprintf(FILE *, const char *, ...);
int printf(const char *, ...);
int sprintf(char *, const char *, ...);
int snprintf(char *, size_t, const char *, ...);
#ifdef __YARIXOS__
int fseeko(FILE *, off_t, int);
off_t ftello(FILE *);
int sscanf(const char *, const char *, ...);
int vsscanf(const char *, const char *, va_list);
#endif
int asprintf(char **, const char *, ...);
int vasprintf(char **, const char *, va_list);
int vsnprintf(char *, size_t, const char *, va_list);
void perror(const char *);
int remove(const char *);
int rename(const char *, const char *);
#ifdef __cplusplus
}
#endif
