#pragma once
typedef unsigned long jmp_buf[24];
int setjmp(jmp_buf) __attribute__((returns_twice));
_Noreturn void longjmp(jmp_buf, int);
