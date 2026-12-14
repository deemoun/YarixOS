/* Freestanding helpers for ports. Unreferenced functions are removed by LLD. */
#include <ctype.h>
#include <errno.h>
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <strings.h>
#include <string.h>

void *reallocarray(void *p, size_t n, size_t size) {
    size_t bytes;
    if (__builtin_mul_overflow(n,size,&bytes)) { errno=ENOMEM; return NULL; }
    return realloc(p,bytes);
}
size_t strnlen(const char *s,size_t n) {
    size_t i=0;
    while (i<n && s[i]) ++i;
    return i;
}
char *strndup(const char *s,size_t n) {
    size_t len=strnlen(s,n);
    char *out=malloc(len+1);
    if (!out) { errno=ENOMEM; return NULL; }
    memcpy(out,s,len);
    out[len]=0;
    return out;
}
char *strdup(const char *s) { return strndup(s,SIZE_MAX); }
char *strchr(const char *s,int c) {
    do { if (*s==(char)c) return (char *)s; } while (*s++);
    return NULL;
}
char *strrchr(const char *s,int c) {
    const char *last=NULL;
    do { if (*s==(char)c) last=s; } while (*s++);
    return (char *)last;
}
char *strstr(const char *s,const char *needle) {
    if (!*needle) return (char *)s;
    size_t n=strlen(needle);
    for (;*s;++s) if (*s==*needle && !strncmp(s,needle,n)) return (char *)s;
    return NULL;
}
char *strncpy(char *dst,const char *s,size_t n) {
    size_t len=strnlen(s,n);
    memcpy(dst,s,len);
    memset(dst+len,0,n-len);
    return dst;
}
char *strncat(char *dst,const char *s,size_t n) {
    char *end=dst+strlen(dst);
    size_t len=strnlen(s,n);
    memcpy(end,s,len);
    end[len]=0;
    return dst;
}
char *strcat(char *dst,const char *s) { return strncat(dst,s,SIZE_MAX); }
int strncasecmp(const char *s,const char *t,size_t n) {
    while(n--) {
        int d=tolower((unsigned char)*s)-tolower((unsigned char)*t);
        if(d || !*s) return d;
        ++s; ++t;
    }
    return 0;
}
int strcasecmp(const char *a,const char *b) { return strncasecmp(a,b,SIZE_MAX); }
int strcoll(const char *a,const char *b) { return strcmp(a,b); }
size_t strspn(const char *s,const char *set) {
    size_t n=0;
    while(s[n] && strchr(set,s[n])) ++n;
    return n;
}
size_t strcspn(const char *s,const char *set) {
    size_t n=0;
    while(s[n] && !strchr(set,s[n])) ++n;
    return n;
}
char *strpbrk(const char *s,const char *set) {
    s+=strcspn(s,set);
    return *s ? (char *)s : NULL;
}
char *strtok_r(char *s,const char *sep,char **save) {
    if (!s) s=*save;
    if (!s) return NULL;
    s+=strspn(s,sep);
    if (!*s) { *save=s; return NULL; }
    char *end=s+strcspn(s,sep);
    if (*end) *end++=0;
    *save=end;
    return s;
}
char *strtok(char *s,const char *sep) {
    static char *next;
    return strtok_r(s,sep,&next);
}
int atoi(const char *s) {return (int)strtol(s,NULL,10);}
int abs(int n) {return n<0 ? -n : n;}

typedef int (*Compare)(const void *, const void *);
static void swap(unsigned char *a,unsigned char *b,size_t size) {
    while(size--) {unsigned char t=*a; *a++=*b; *b++=t;}
}
/* In-place heapsort keeps memory constant even on sorted or adversarial input. */
static void sift(unsigned char *a,size_t i,size_t n,size_t width,Compare cmp) {
    while(i<n/2) {
        size_t j=i*2+1;
        if(j+1<n && cmp(a+j*width,a+(j+1)*width)<0) ++j;
        if(cmp(a+i*width,a+j*width)>=0) break;
        swap(a+i*width,a+j*width,width);
        i=j;
    }
}
void qsort(void *data,size_t n,size_t width,Compare cmp) {
    unsigned char *a=data;
    if(!width || n>SIZE_MAX/width) return;
    for(size_t i=n/2;i;) sift(a,--i,n,width,cmp);
    while(n>1) {
        swap(a,a+(--n)*width,width);
        sift(a,0,n,width,cmp);
    }
}
void *bsearch(const void *key,const void *data,size_t n,size_t width,Compare cmp) {
    const unsigned char *a=data;
    if(!width || n>SIZE_MAX/width) return NULL;
    while(n) {
        size_t i=n/2;
        const unsigned char *p=a+i*width;
        int c=cmp(key,p);
        if(!c) return (void *)p;
        if(c>0) { a=p+width; n-=i+1; } else n=i;
    }
    return NULL;
}
off_t ftello(FILE *f) {return ftell(f);}
int fseeko(FILE *f,off_t off,int whence) {return fseek(f,off,whence);}
int getchar(void) {return getc(stdin);}
int putchar(int c) {return putc(c,stdout);}
int vprintf(const char *fmt,va_list args) {return vfprintf(stdout,fmt,args);}
ssize_t getdelim(char **line,size_t *size,int delim,FILE *stream) {
    if(!line || !size || !stream) {errno=EINVAL;return -1;}
    size_t n=0;
    for(;;) {
        if(n>=(size_t)PTRDIFF_MAX) {errno=EOVERFLOW;return -1;}
        if(!*line || *size<=n+1) {
            size_t cap=n<64?128:(n+1)*2;
            char *s=realloc(*line,cap);
            if(!s) {errno=ENOMEM;return -1;}
            *line=s;
            *size=cap;
        }
        int c=getc(stream);
        if(c==EOF) {
            if(ferror(stream) || !n) return -1;
            break;
        }
        (*line)[n++]=(char)c;
        if(c==(unsigned char)delim) break;
    }
    (*line)[n]=0;
    return (ssize_t)n;
}
ssize_t getline(char **line,size_t *size,FILE *stream) {return getdelim(line,size,'\n',stream);}

#include <time.h>
int clock_nanosleep(clockid_t id,int flags,const struct timespec *when,struct timespec *rem) {
    if (!when || (id!=CLOCK_REALTIME && id!=CLOCK_MONOTONIC) ||
        (flags!=0 && flags!=TIMER_ABSTIME) || when->tv_sec<0 ||
        when->tv_nsec<0 || when->tv_nsec>=1000000000) return EINVAL;
    struct timespec delay=*when;
    if(flags==TIMER_ABSTIME) {
        struct timespec now;
        if(clock_gettime(id,&now)) return errno;
        delay.tv_sec-=now.tv_sec;
        delay.tv_nsec-=now.tv_nsec;
        if(delay.tv_nsec<0){--delay.tv_sec;delay.tv_nsec+=1000000000;}
        if(delay.tv_sec<0) return 0;
        rem=NULL;
    }
    return nanosleep(&delay,rem) ? errno : 0;
}

#include <fcntl.h>
#include <unistd.h>
extern int yarix_entropy(void *, int);
int mkstemp(char *pattern) { return mkstemps(pattern, 0); }
int mkstemps(char *pattern, int suffix) {
    size_t len = strlen(pattern);
    if (suffix < 0 || (size_t)suffix > len || (len -= suffix) < 6 ||
        memcmp(pattern + len - 6, "XXXXXX", 6)) {
        errno = EINVAL;
        return -1;
    }
    static const char alphabet[] = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-";
    for (int attempt = 0; attempt < 128; ++attempt) {
        unsigned char bytes[6];
        if (yarix_entropy(bytes, 6) != 6) {
            errno = EIO;
            return -1;
        }
        for (int i = 0; i < 6; ++i) pattern[len-6+i] = alphabet[bytes[i] & 63];
        // PRIVATE_CREATE applies at inode creation, without changing another thread's umask.
        int fd = open(pattern, O_CREAT | O_EXCL | O_RDWR | 0x10000000, 0600);
        if (fd >= 0 || errno != EEXIST) return fd;
    }
    errno = EEXIST;
    return -1;
}

#include "timers.inc"
#include "calendar.inc"
#include "accounts.inc"
#include "aio.inc"
#include "shm.inc"
