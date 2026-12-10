// Link the actual DOSBox flag evaluator with a guest-owned register file.
#include "dosbox.h"
#include "cpu.h"
#include "lazyflags.h"

CPU_Regs cpu_regs;

extern "C" int check_dos_flags() {
    for (unsigned a = 0; a < 256; ++a) {
        for (unsigned b = 0; b < 256; ++b) {
            unsigned sum = a + b;
            lflags.type = t_ADDb;
            lf_var1b = a;
            lf_var2b = b;
            lf_resb = sum;
            if (!!get_CF() != (sum > 255) || !!get_ZF() != ((sum & 255) == 0))
                return 1;
        }
    }
    return 0;
}
