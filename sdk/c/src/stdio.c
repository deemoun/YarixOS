#include <stdio.h>
#include <stdlib.h>
#include <fcntl.h>
#include <errno.h>
#include <stdarg.h>
#define NANOPRINTF_IMPLEMENTATION
#define NANOPRINTF_USE_FIELD_WIDTH_FORMAT_SPECIFIERS 1
#define NANOPRINTF_USE_PRECISION_FORMAT_SPECIFIERS 1
#define NANOPRINTF_USE_FLOAT_FORMAT_SPECIFIERS 0
#define NANOPRINTF_USE_LARGE_FORMAT_SPECIFIERS 1
#define NANOPRINTF_USE_BINARY_FORMAT_SPECIFIERS 0
#define NANOPRINTF_USE_WRITEBACK_FORMAT_SPECIFIERS 0
#include "nanoprintf.h"

struct _IO_FILE {
    int active, fd, readable, writable, error, eof, tty_checked, line_buffered;
    size_t pos, end, pending;
    unsigned char *caller_buffer;
    int unbuffered;

};
static FILE streams[16] = {
    {.active=1, .fd=0, .readable=1},
    {.active=1, .fd=1, .writable=1},
    {.active=1, .fd=2, .writable=1}
};
enum { BUFFER_SIZE = BUFSIZ };
static unsigned char buffers[16][BUFFER_SIZE];
static unsigned char *buffer(FILE *f) { return f->caller_buffer ? f->caller_buffer : buffers[f - streams]; }
FILE *stdin = streams, *stdout = streams + 1, *stderr = streams + 2;

static int mode_flags(const char *mode) {
    int flags;
    switch (*mode++) {
    case 'r': flags = O_RDONLY; break;
    case 'w': flags = O_WRONLY | O_CREAT | O_TRUNC; break;
    case 'a': flags = O_WRONLY | O_CREAT | O_APPEND; break;
    default: errno = EINVAL; return -1;
    }
    while (*mode) {
        if (*mode == '+') flags = (flags & ~3) | O_RDWR;
        else if (*mode != 'b') { errno = EINVAL; return -1; }
        ++mode;
    }
    return flags;
}
FILE *fdopen(int fd, const char *mode) {
    int flags = mode_flags(mode);
    if (flags < 0 || fcntl(fd, F_GETFD) < 0) return NULL;
    for (size_t i=0; i<sizeof streams/sizeof *streams; ++i) {
        if (!streams[i].active) {
            streams[i] = (FILE){.active=1, .fd=fd, .readable=(flags&3)!=O_WRONLY, .writable=(flags&3)!=O_RDONLY};
            return &streams[i];
        }
    }
    errno = EMFILE; return NULL;
}
FILE *fopen(const char *path, const char *mode) {
    int flags = mode_flags(mode);
    if (flags < 0) return NULL;
    int fd = open(path, flags, 0666);
    if (fd < 0) return NULL;
    FILE *f = fdopen(fd, mode);
    if (!f) { int saved = errno; close(fd); errno = saved; }
    return f;
}
void setbuf(FILE *f, char *storage) {
    f->caller_buffer = (unsigned char *)storage;
    f->unbuffered = storage == NULL;
    f->line_buffered = 0;
    f->tty_checked = 1;
}
int setvbuf(FILE *f, char *storage, int mode, size_t size) {
    if (mode != _IONBF && mode != _IOLBF && mode != _IOFBF) return -1;
    if (mode != _IONBF && storage && size < BUFSIZ) return -1;
    if (f->pending || f->end) return -1;
    f->caller_buffer = mode == _IONBF ? NULL : (unsigned char *)storage;
    f->unbuffered = mode == _IONBF;
    f->line_buffered = mode == _IOLBF;
    f->tty_checked = 1;
    return 0;
}
int fileno(FILE *f) { return f->fd; }
int feof(FILE *f) { return f->eof; }
int ferror(FILE *f) { return f->error; }
static int fail(FILE *f) { f->error = 1; return EOF; }
static int flush_output(FILE *f) {
    size_t sent = 0;
    while (sent < f->pending) {
        ssize_t n = write(f->fd, buffer(f)+sent, f->pending-sent);
        if (n <= 0) {
            if (!n) errno = EIO;
            f->pending -= sent;
            for (size_t i=0; i<f->pending; ++i) buffer(f)[i] = buffer(f)[i+sent];
            return fail(f);
        }
        sent += (size_t)n;
    }
    f->pending = 0; return 0;
}
int fflush(FILE *f) {
    if (f) return flush_output(f);
    int rc = 0;
    for (size_t i=0; i<sizeof streams/sizeof *streams; ++i)
        if (streams[i].active && flush_output(&streams[i]) < 0) rc = EOF;
    return rc;
}
int fclose(FILE *f) {
    int rc = flush_output(f);
    if (close(f->fd) < 0) rc = EOF;
    f->active = 0; return rc;
}
static int prepare_read(FILE *f) {
    if (!f->readable) { errno = EBADF; return fail(f); }
    if (f->eof || (f->pending && flush_output(f)<0)) return EOF;
    if (f->pos == f->end) {
        ssize_t n = read(f->fd, buffer(f), f->unbuffered ? 1 : BUFFER_SIZE);
        if (n < 0) return fail(f);
        if (!n) { f->eof = 1; return EOF; }
        f->pos = 0; f->end = (size_t)n;
    }
    return 0;
}
int getc(FILE *f) {
    return prepare_read(f) == EOF ? EOF : buffer(f)[f->pos++];
}
void clearerr(FILE *f) { f->error=f->eof=0; }
int ungetc(int c, FILE *f) {
    if (c==EOF || !f->readable || (f->pending && flush_output(f)<0)) return EOF;
    if (!f->pos) {
        if (f->end) return EOF;
        f->pos=f->end=1;
    }
    f->eof=0;
    return buffer(f)[--f->pos]=(unsigned char)c;
}
int fgetc(FILE *f) { return getc(f); }
size_t fread(void *dst, size_t size, size_t count, FILE *f) {
    size_t total;
    if (!size || !count) return 0;
    if (__builtin_mul_overflow(size, count, &total)) {
        errno = EOVERFLOW; fail(f); return 0;
    }
    size_t done = 0;
    while (done < total && prepare_read(f) != EOF) {
        size_t n = f->end - f->pos;
        if (n > total - done) n = total - done;
        __builtin_memcpy((unsigned char *)dst + done, buffer(f) + f->pos, n);
        f->pos += n;
        done += n;
    }
    return done / size;
}
static int prepare_write(FILE *f) {
    if (!f->writable) { errno = EBADF; return fail(f); }
    if (f->end > f->pos && lseek(f->fd, -(long)(f->end-f->pos), SEEK_CUR)<0) return fail(f);
    f->end = f->pos = 0;
    if (f == stdout && !f->tty_checked) {
        int saved = errno;
        f->line_buffered = isatty(f->fd);
        f->tty_checked = 1;
        errno = saved;
    }
    return 0;
}
int putc(int c, FILE *f) {
    if (prepare_write(f) == EOF) return EOF;
    if (f->pending == BUFFER_SIZE && flush_output(f)<0) return EOF;
    buffer(f)[f->pending++] = (unsigned char)c;
    if ((f->unbuffered || f == stderr || (c == '\n' && f->line_buffered)) && flush_output(f) < 0) return EOF;
    return (unsigned char)c;
}
int fputc(int c, FILE *f) { return putc(c, f); }
size_t fwrite(const void *src, size_t size, size_t count, FILE *f) {
    size_t total;
    if (!size || !count) return 0;
    if (__builtin_mul_overflow(size, count, &total)) {
        errno = EOVERFLOW; fail(f); return 0;
    }
    if (prepare_write(f) == EOF) return 0;
    const unsigned char *bytes = src;
    size_t done = 0;
    while (done < total) {
        if (f->pending == BUFFER_SIZE && flush_output(f) == EOF) break;
        size_t n = BUFFER_SIZE - f->pending;
        if (n > total - done) n = total - done;
        __builtin_memcpy(buffer(f) + f->pending, bytes + done, n);
        f->pending += n;
        int flush = f->unbuffered || f == stderr;
        if (f->line_buffered) {
            for (size_t i = 0; i < n; ++i)
                if (bytes[done + i] == '\n') { flush = 1; break; }
        }
        if (flush && flush_output(f) == EOF) break;
        done += n;
    }
    return done / size;
}
int puts(const char *s) {
    if (fputs(s, stdout) == EOF) return EOF;
    return putc('\n', stdout);
}

int fputs(const char *s, FILE *f) {
    while (*s) if (putc((unsigned char)*s++,f)==EOF) return EOF;
    return 0;
}
char *fgets(char *s, int size, FILE *f) {
    if (size<=0) return NULL;
    int i=0;
    while (i<size-1) {
        int c=getc(f);
        if (c==EOF) { if (!i || ferror(f)) return NULL; break; }
        s[i++]=(char)c;
        if (c=='\n') break;
    }
    s[i]=0; return s;
}
int fseek(FILE *f, long offset, int whence) {
    if (flush_output(f)<0) return -1;
    if (whence==SEEK_CUR && __builtin_sub_overflow(offset,(long)(f->end-f->pos),&offset)) {
        errno=EOVERFLOW; return -1;
    }
    if (lseek(f->fd,offset,whence)<0) return -1;
    f->end=f->pos=0; f->eof=0; return 0;
}
long ftell(FILE *f) {
    long pos=lseek(f->fd,0,SEEK_CUR);
    if (pos<0) return -1;
    if (__builtin_add_overflow(pos,(long)f->pending-(long)(f->end-f->pos),&pos)) {
        errno=EOVERFLOW; return -1;
    }
    return pos;
}
void rewind(FILE *f) { (void)fseek(f,0,SEEK_SET); f->error=0; }
struct printer { FILE *stream; int failed; };
static void emit(int c, void *ctx) {
    struct printer *p=ctx;
    if (!p->failed && putc(c,p->stream)==EOF) p->failed=1;
}
static int print(FILE *f, const char *fmt, va_list ap) {
    struct printer p={f,0};
    int n=npf_vpprintf(emit,&p,fmt,ap);
    return p.failed ? -1 : n;
}
int vfprintf(FILE *f,const char *fmt,va_list ap) { return print(f,fmt,ap); }
int fprintf(FILE *f,const char *fmt,...) {
    va_list ap; va_start(ap,fmt); int n=print(f,fmt,ap); va_end(ap); return n;
}
int printf(const char *fmt,...) {
    va_list ap; va_start(ap,fmt); int n=print(stdout,fmt,ap); va_end(ap); return n;
}
int vasprintf(char **out, const char *format, va_list args) {
    *out = NULL;
    va_list copy;
    va_copy(copy, args);
    int length = vsnprintf(NULL, 0, format, copy);
    va_end(copy);
    if (length < 0) return -1;
    char *buffer = malloc((size_t)length + 1);
    if (!buffer) { errno = ENOMEM; return -1; }
    int written = vsnprintf(buffer, (size_t)length + 1, format, args);
    if (written != length) { free(buffer); return -1; }
    *out = buffer;
    return written;
}

int vsnprintf(char *s, size_t size, const char *fmt, va_list ap) {
    if (size > __INT_MAX__) { errno = EOVERFLOW; return -1; }
    return npf_vsnprintf(s, size, fmt, ap);
}
int snprintf(char *s, size_t size, const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    int length = vsnprintf(s, size, fmt, ap);
    va_end(ap);
    return length;
}
int sprintf(char *s,const char *fmt,...) {
    va_list ap; va_start(ap,fmt); int n=npf_vsnprintf(s,(size_t)-1,fmt,ap); va_end(ap); return n;
}
void perror(const char *s) {
    int e=errno;
    fprintf(stderr,"%s%sYarixOS errno %d\n",s?s:"",s&&*s?": ":"",e);
    errno=e;
}
extern _Noreturn void yarix_exit(int);
_Noreturn void exit(int code) { fflush(NULL); yarix_exit(code); }

int asprintf(char **out, const char *format, ...) {
    va_list args;
    va_start(args, format);
    int result = vasprintf(out, format, args);
    va_end(args);
    return result;
}
