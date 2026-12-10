extern "C" {
#include <stdio.h>
#include <stdlib.h>

int check_dos_flags(void);
int check_cxx_runtime(int argc) __attribute__((weak));

}

extern "C" void abort() { exit(134); }

struct Fault { int code; };
struct Scope {
    unsigned &cleanups;
    ~Scope() { ++cleanups; }
};

[[gnu::noinline]] static void raise_fault(unsigned &cleanups, int code) {
    Scope scope{cleanups};
    throw Fault{code};
}

extern "C" int main(int argc, char **) {
    int status = check_dos_flags();
    printf("DOSBox CPU flags: %s (65536 byte additions)\n", status ? "FAIL" : "PASS");
    unsigned cleanups = 0;
    try {
        raise_fault(cleanups, argc);
    } catch (const Fault &fault) {
        bool ok = fault.code == argc && cleanups == 1;
        printf("DOSBox C++ typed exception and cleanup: %s\n", ok ? "PASS" : "FAIL");
        if (!ok) return 1;
        if (check_cxx_runtime) {
            int stl = check_cxx_runtime(argc);
            printf("DOSBox C++ string/vector: %s\n", stl ? "FAIL" : "PASS");
            if (stl) return 1;
        }
        return status;
    }
    return 1;
}
