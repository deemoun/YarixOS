#pragma once
#define HUGE_VAL __builtin_huge_val()
#define isnan __builtin_isnan
#define isinf __builtin_isinf
#define isfinite __builtin_isfinite
#define signbit __builtin_signbit
double pow(double, double), floor(double), ceil(double), fmod(double, double), frexp(double, int *),
    ldexp(double, int);
#define fabs __builtin_fabs
double sin(double), cos(double), tan(double), asin(double), acos(double), atan2(double, double);
double exp(double), log(double), log2(double), log10(double), sqrt(double);
