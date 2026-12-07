#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define CHECK(expr) do { if (!(expr)) return __LINE__; } while (0)
int main(void) {
    FILE *f = fopen("stdio-test", "w+");
    CHECK(f && fprintf(f, "%s %02x\ntail", "hi", 10) == 10 && ftell(f) == 10);
    rewind(f);
    char line[8];
    CHECK(fgets(line, sizeof line, f) && !strcmp(line, "hi 0a\n"));
    CHECK(ftell(f) == 6 && fseek(f, -1, SEEK_CUR) == 0 && getc(f) == '\n');
    CHECK(fgets(line, sizeof line, f) && !strcmp(line, "tail"));
    CHECK(!fgets(line, sizeof line, f) && feof(f) && !ferror(f));
    CHECK(fclose(f) == 0);
    int ends[2];
    CHECK(pipe(ends) == 0 && close(ends[0]) == 0);
    f = fdopen(ends[1], "w");
    CHECK(f && fputs("buffered", f) >= 0);
    CHECK(fflush(f) == EOF && ferror(f) && errno == EPIPE);
    CHECK(fclose(f) == EOF);
    CHECK(printf("flushed on return") == 17);
    return 0;
}
