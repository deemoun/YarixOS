#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define CHECK(expr) do { if (!(expr)) return __LINE__; } while (0)
int main(void) {
    CHECK(signal(SIGPIPE, SIG_IGN) != SIG_ERR);
    char buf[] = "ABCDEFG";
    CHECK(sprintf(buf + 1, "%s", "ok") == 2 && !strcmp(buf + 1, "ok"));
    CHECK(buf[0] == 'A' && buf[4] == 'E');
    CHECK(snprintf(buf, 4, "%s", "hello") == 5 && !strcmp(buf, "hel"));
    CHECK(snprintf(NULL, 0, "%d", -123) == 4);
    CHECK(snprintf(buf, 0, "x") == 1 && buf[0] == 'h');
    CHECK(snprintf(buf, 1, "x") == 1 && buf[0] == 0 && buf[1] == 'e');
    FILE *f = fopen("stdio-test", "w+");
    CHECK(f && fprintf(f, "%s %02x\ntail", "hi", 10) == 10 && ftell(f) == 10);
    rewind(f);
    char line[8];
    CHECK(fgets(line, sizeof line, f) && !strcmp(line, "hi 0a\n"));
    CHECK(ftell(f) == 6 && fseek(f, -1, SEEK_CUR) == 0 && getc(f) == '\n');
    CHECK(fgets(line, sizeof line, f) && !strcmp(line, "tail"));
    CHECK(!fgets(line, sizeof line, f) && feof(f) && !ferror(f));
    CHECK(fclose(f) == 0);
    static unsigned char data[8195], copy[8196];
    for (size_t i = 0; i < sizeof data; ++i) data[i] = (unsigned char)i;
    f = fopen("stdio-test", "w+");
    CHECK(f && fwrite(data, 5, 1639, f) == 1639);
    rewind(f);
    CHECK(getc(f) == 0 && fread(copy, 3, 2732, f) == 2731);
    CHECK(feof(f) && !ferror(f));
    for (size_t i = 1; i < sizeof data; ++i) CHECK(copy[i-1] == data[i]);
    CHECK(fread(NULL, 0, 1, f) == 0 && fwrite(NULL, 1, 0, f) == 0);
    CHECK(fclose(f) == 0);
    int ends[2];
    CHECK(pipe(ends) == 0 && close(ends[0]) == 0);
    f = fdopen(ends[1], "w");
    CHECK(f && fwrite(data, 1, sizeof data, f) < sizeof data && ferror(f) && errno == EPIPE);
    CHECK(fflush(f) == EOF && ferror(f) && errno == EPIPE);
    CHECK(fclose(f) == EOF);
    CHECK(printf("flushed on return") == 17);
    return 0;
}
