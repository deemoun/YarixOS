#include <stdio.h>
#include <string.h>
#define COMMAND(fn) int git_##fn(int, char **)
COMMAND(init_db);
COMMAND(hash_object);
COMMAND(cat_file);
COMMAND(update_cache);
COMMAND(write_tree);
int main(int argc, char **argv) {
    if (argc > 1) {
        ++argv;
        --argc;
        if (!strcmp(*argv, "--version"))
            return puts("git version 0.99 (Yarix local plumbing)") < 0;
        if (!strcmp(*argv, "init") || !strcmp(*argv, "init-db"))
            return git_init_db(argc, argv);
        if (!strcmp(*argv, "hash-object"))
            return git_hash_object(argc, argv);
        if (!strcmp(*argv, "cat-file"))
            return git_cat_file(argc, argv);
        if (!strcmp(*argv, "update-cache"))
            return git_update_cache(argc, argv);
        if (!strcmp(*argv, "write-tree"))
            return git_write_tree(argc, argv);
    }
    fprintf(stderr, "git: init | hash-object | cat-file | update-cache | write-tree\n");
    return 1;
}

/* The SDK runs its destructor list on normal process exit. */
extern int __cxa_atexit(void (*)(void *), void *, void *);
static void invoke(void *callback) { ((void (*)(void))callback)(); }
int atexit(void (*callback)(void)) { return __cxa_atexit(invoke, (void *)callback, NULL); }
