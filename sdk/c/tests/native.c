#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <errno.h>
#include <string.h>
#include <strings.h>
#include <sys/mman.h>
#include <zlib.h>
#define CHECK(x) do { if (!(x)) {fprintf(stderr,"failed line %d errno %d\n",__LINE__,errno);return 1;} } while (0)

static int compare(const void *a, const void *b) {
    int x=*(const int *)a,y=*(const int *)b;
    return (x>y)-(x<y);
}
int main(void) {
    int nums[]={8,7,8,3,-1,0,2}, key=7;
    qsort(nums,7,sizeof(int),compare);
    CHECK(nums[0]==-1 && nums[6]==8 && bsearch(&key,nums,7,sizeof(int),compare)==nums+4);
    char *s=strndup("A:bc",3), *ctx=NULL;
    CHECK(s && !strcasecmp(strtok_r(s,":",&ctx),"a") && !strcmp(strtok_r(NULL,":",&ctx),"b"));
    CHECK(!reallocarray(s,SIZE_MAX,2) && errno==ENOMEM);
    free(s);
    FILE *f=fopen("/data/native.txt","w+");
    CHECK(f && fputs("abc\n",f)>=0 && !fflush(f));
    int fd=fileno(f);
    char buf[64]={0};
    CHECK(pwrite(fd,"Z",1,1)==1 && pread(fd,buf,3,0)==3 && !strcmp(buf,"aZc"));
    CHECK(ftello(f)==4 && pread(fd,buf,1,-1)==-1 && errno==EINVAL);
    CHECK(!fseeko(f,0,SEEK_SET) && getc(f)=='a' && ungetc('A',f)=='A' && ftell(f)==0);
    size_t cap=0;
    char *line=NULL;
    CHECK(getline(&line,&cap,f)==4 && !strcmp(line,"AZc\n"));
    CHECK(getc(f)==EOF && feof(f) && ungetc('x',f)=='x' && !feof(f) && getc(f)=='x');
    clearerr(f);
    free(line);
    char *copy=mmap(NULL,4,PROT_READ|PROT_WRITE,MAP_PRIVATE,fd,0);
    CHECK(copy!=MAP_FAILED && copy[1]=='Z');
    copy[1]='b';
    CHECK(!munmap(copy,4));
    copy=mmap(NULL,4,PROT_READ,MAP_PRIVATE,fd,0);
    CHECK(copy!=MAP_FAILED && copy[1]=='Z' && !munmap(copy,4));
    CHECK(!fclose(f));
    CHECK(snprintf(buf,sizeof buf,"%zu %lld",(size_t)12,4294967297LL)>0 && !strcmp(buf,"12 4294967297"));
    CHECK(!strcmp(zlibVersion(),"1.3.1"));
    puts("Native SDK PASS");
    return 0;
}
