#pragma once
#include <stddef.h>
_Noreturn void exit(int);
char *getenv(const char *);
long strtol(const char *, char **, int);
unsigned long strtoul(const char *, char **, int);
