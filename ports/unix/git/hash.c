/* Standalone guest front end to modern Git's actual object-store hashing routine. */
#include "git-compat-util.h"
#include "object-store-ll.h"
#include "object.h"
#include "hash.h"
#undef exit

int main(int argc, char **argv) {
    struct object_id oid;
    struct stat st;
    int algorithm = GIT_HASH_SHA1;
    if (argc == 3 && !strcmp(argv[1], "--sha256")) {
        algorithm = GIT_HASH_SHA256;
        ++argv;
        --argc;
    }
    if (argc != 2) {
        fprintf(stderr, "usage: git-hash-object [--sha256] file\n");
        return 2;
    }
    int fd = open(argv[1], O_RDONLY);
    if (fd < 0 || fstat(fd, &st) || !S_ISREG(st.st_mode)) {
        fprintf(stderr, "cannot read %s\n", argv[1]);
        return 1;
    }
    void *data = st.st_size ? mmap(NULL, st.st_size, PROT_READ, MAP_PRIVATE, fd, 0) : NULL;
    close(fd);
    if (data == MAP_FAILED)
        return 1;
    const struct git_hash_algo *algo = &hash_algos[algorithm];
    hash_object_file(algo, data ? data : "", st.st_size, OBJ_BLOB, &oid);
    if (data)
        munmap(data, st.st_size);
    for (size_t i = 0; i < algo->rawsz; ++i)
        printf("%02x", oid.hash[i]);
    puts("");
    return 0;
}

/* Standalone error reporting without the rest of Git's command dispatcher. */
void die(const char *fmt, ...) {
    va_list args;
    va_start(args, fmt);
    vfprintf(stderr, fmt, args);
    va_end(args);
    exit(128);
}
void BUG_fl(const char *file, int line, const char *fmt, ...) {
    fprintf(stderr, "%s:%d: ", file, line);
    va_list args;
    va_start(args, fmt);
    vfprintf(stderr, fmt, args);
    va_end(args);
    abort();
}
#undef htonl
uint32_t htonl(uint32_t x) { return __builtin_bswap32(x); }
