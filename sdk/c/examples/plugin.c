#include <dlfcn.h>
#include <stdio.h>
int main(int argc, char **argv) {
    if (argc != 2) return 1;
    void *lib = dlopen(argv[1], RTLD_NOW);
    if (!lib) { puts(dlerror()); return 2; }
    void *again = dlopen(argv[1], RTLD_LAZY | RTLD_NOLOAD);
    if (again != lib || dlclose(again)) return 6;
    if (dlsym(lib,"missing") || !dlerror()) return 3;
    int (*square)(int) = (int (*)(int))dlsym(lib,"square");
    if (!square || square(7) != 49) return 4;
    if (dlclose(lib)) return 5;
    puts("Native DSO PASS");
    return 0;
}
