#pragma once
#include <stddef.h>
#include <unistd.h>
#define EOF (-1)
typedef struct yarix_stream FILE;
extern FILE *stdin, *stdout, *stderr;
FILE *fopen(const char *, const char *);
FILE *fdopen(int, const char *);
int fileno(FILE *);
int fflush(FILE *);
int fclose(FILE *);
int fseek(FILE *, long, int);
long ftell(FILE *);
void rewind(FILE *);
int getc(FILE *);
int putc(int, FILE *);
int fputs(const char *, FILE *);
char *fgets(char *, int, FILE *);
int feof(FILE *);
int ferror(FILE *);
int fprintf(FILE *, const char *, ...);
int printf(const char *, ...);
int sprintf(char *, const char *, ...);
void perror(const char *);
int rename(const char *, const char *);
