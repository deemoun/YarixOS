// The SDK startup initializes the shared runtime first, then enters the client.
typedef int (*Main)(int, char **);
#ifdef CLIENT
extern void (*__init_array_start[])(void), (*__init_array_end[])(void);
extern int main(int, char **);
extern _Noreturn void yarix_enter(void *, Main, const void *);
static int application(int argc, char **argv) {
    for (void (**init)(void) = __init_array_start; init < __init_array_end; ++init)
        (*init)();
    return main(argc, argv);
}
_Noreturn void _start(void *info) {
#ifdef __x86_64__
    // The runtime is already mapped and version-checked. Bind only imported
    // slots in the private GOT before jumping into the SDK or any constructor.
    extern unsigned long __got_start[], __got_end[], yarix_exports[];
    for (unsigned long *slot = __got_start; slot < __got_end; ++slot) {
        if (*slot >> 63) {
            unsigned long index = *slot & ~(1ul << 63);
            if (index >= EXPORT_COUNT)
                __builtin_trap();
            *slot = yarix_exports[index];
        }
    }
#endif
#ifdef HAS_EXCEPTIONS
    extern const char __eh_frame_start[];
    yarix_enter(info, application, __eh_frame_start);
#else
    yarix_enter(info, application, 0);
#endif
}
#else
extern _Noreturn void _start(void *);
static Main client;
static const void *client_frames;
extern void __unw_add_dynamic_eh_frame_section(unsigned long);
_Noreturn void yarix_enter(void *info, Main entry, const void *frames) {
    client_frames = frames;
    client = entry;
    _start(info);
}
int main(int argc, char **argv) {
    // The bare-metal unwinder knows only this image's .eh_frame by default.
    // Register the client's FDEs after the runtime allocator has initialized.
    if (client_frames)
        __unw_add_dynamic_eh_frame_section((unsigned long)client_frames);
    return client(argc, argv);
}
#endif
