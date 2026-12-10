#include <ctype.h>
#include <stdarg.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>

extern int yarix_dos_decimal(const char *, size_t, double *);

double strtod(const char *text, char **end) {
    const char *p = text;
    while (isspace((unsigned char)*p)) ++p;
    const char *start = p;
    if (*p == '-' || *p == '+') ++p;
    const char *digits = p;
    while (isdigit((unsigned char)*p)) ++p;
    int any = p != digits;
    if (*p == '.') {
        const char *fraction = ++p;
        while (isdigit((unsigned char)*p)) ++p;
        any |= p != fraction;
    }
    if (any && (*p == 'e' || *p == 'E')) {
        const char *exponent = p++;
        if (*p == '-' || *p == '+') ++p;
        const char *first = p;
        while (isdigit((unsigned char)*p)) ++p;
        if (p == first) p = exponent;
    }
    double value = 0;
    if (!any || yarix_dos_decimal(start, (size_t)(p-start), &value)) p = text;
    if (end) *end = (char *)p;
    return value;
}

// Formats used by the DOS shell, CUE and CHD readers.
int sscanf(const char *input, const char *format, ...) {
    va_list args;
    va_start(args, format);
    int assigned = 0;
    while (*format) {
        if (isspace((unsigned char)*format)) {
            while (isspace((unsigned char)*input)) ++input;
            ++format;
            continue;
        }
        if (*format++ != '%') {
            if (*input != format[-1]) break;
            ++input;
            continue;
        }
        while (isspace((unsigned char)*input)) ++input;
        unsigned width = 0;
        while (isdigit((unsigned char)*format)) width = width * 10 + (*format++ - '0');
        char kind = *format++;
        if (kind == 's' && width) {
            char *dest = va_arg(args, char *);
            unsigned n = 0;
            while (n < width && input[n] && !isspace((unsigned char)input[n])) {
                dest[n] = input[n];
                ++n;
            }
            if (!n) break;
            dest[n] = 0;
            input += n;
        } else if (kind == 'd' || kind == 'u' || kind == 'X') {
            char *end;
            unsigned long number = strtoul(input, &end, kind == 'X' ? 16 : 10);
            if (end == input) break;
            if (kind == 'd') *va_arg(args, int *) = (int)number;
            else *va_arg(args, unsigned *) = (unsigned)number;
            input = end;
        } else break;
        ++assigned;
    }
    va_end(args);
    return assigned;
}

int access(const char *path, int mode) {
    struct stat metadata;
    return mode == 0 ? stat(path, &metadata) : -1;
}

extern int yarix_dos_utc(long, int *);
struct tm *localtime(const time_t *timep) {
    static struct tm result;
    int fields[8];
    if (!timep || yarix_dos_utc(*timep, fields)) return NULL;
    result.tm_year = fields[0]-1900;
    result.tm_mon = fields[1]-1;
    result.tm_mday = fields[2];
    result.tm_hour = fields[3];
    result.tm_min = fields[4];
    result.tm_sec = fields[5];
    result.tm_wday = fields[6];
    result.tm_yday = fields[7];
    return &result;
}
