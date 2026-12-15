// Minimal entry point for the QEMU 10 framework shipped with UTM on macOS.
// The framework provides main-loop functions without a standalone executable.
#define GL_SILENCE_DEPRECATION
#include <OpenGL/gl.h>
#include <stdio.h>

extern void qemu_init(int, char **, char **);
extern int qemu_main_loop(void);
extern void qemu_cleanup(void);

int main(int argc, char **argv, char **env) {
    qemu_init(argc, argv, env);
    const GLubyte *name = glGetString(GL_RENDERER);
    fprintf(stderr, "Host renderer: %s\n", name ? (const char *)name : "unknown");
    int result = qemu_main_loop();
    qemu_cleanup();
    return result;
}
