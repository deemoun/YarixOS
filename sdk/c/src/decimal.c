// Decimal conversion for the installed C SDK. The Rust parser handles rounding.
#include <ctype.h>
#include <stdlib.h>
extern int yarix_dos_decimal(const char *, size_t, double *);

double strtod(const char *text, char **end) {
    const char *p = text;
    while (isspace((unsigned char)*p))
        ++p;
    const char *start = p;
    if (*p == '-' || *p == '+')
        ++p;
    const char *digits = p;
    while (isdigit((unsigned char)*p))
        ++p;
    int any = p != digits;
    if (*p == '.') {
        const char *fraction = ++p;
        while (isdigit((unsigned char)*p))
            ++p;
        any |= p != fraction;
    }
    if (any && (*p == 'e' || *p == 'E')) {
        const char *exponent = p++;
        if (*p == '-' || *p == '+')
            ++p;
        const char *first = p;
        while (isdigit((unsigned char)*p))
            ++p;
        if (p == first)
            p = exponent;
    }
    double value = 0;
    if (!any || yarix_dos_decimal(start, (size_t)(p - start), &value))
        p = text;
    if (end)
        *end = (char *)p;
    return value;
}

#include <stdint.h>
double frexp(double x, int *exp) {
    union {
        double f;
        uint64_t bits;
    } u = {x};
    int e = (u.bits >> 52) & 2047;
    *exp = 0;
    if (e == 2047 || x == 0)
        return x;
    if (!e) {
        double v = frexp(x * 0x1p54, exp);
        *exp -= 54;
        return v;
    }
    *exp = e - 1022;
    u.bits = (u.bits & 0x800fffffffffffffULL) | 0x3fe0000000000000ULL;
    return u.f;
}
