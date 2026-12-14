// CPython 3.11 calls this hook only for interactive terminal input. Yarix
// terminals deliver raw keystrokes, so stdio's default fgets neither echoes
// the line nor recognizes the Return key. Keep pipes on CPython's stdio path.
typedef char *(*python_reader)(void *, void *, const char *);
extern python_reader PyOS_ReadlineFunctionPointer __attribute__((weak));
extern void *PyMem_RawRealloc(void *, unsigned long) __attribute__((weak));
extern void PyMem_RawFree(void *) __attribute__((weak));
extern int fflush(void *);
extern int fgetc(void *);
extern int fputs(const char *, void *);
extern int fputc(int, void *);
extern void *stderr;

static char *python_line(void *input, void *output, const char *prompt) {
    unsigned long used = 0, capacity = 128;
    char *line = PyMem_RawRealloc(0, capacity);
    if (!line) return 0;
    fflush(output);
    if (prompt) fputs(prompt, stderr);
    for (;;) {
        fflush(stderr);
        int ch = fgetc(input);
        if (ch < 0 || ch == 4) {
            if (!used) break;
            if (ch == 4) continue;
            ch = '\n';
        }
        if (ch == '\r' || ch == '\n') {
            line[used++] = '\n';
            fputs("\r\n", stderr);
            fflush(stderr);
            break;
        }
        if (ch == 127 || ch == 8 || ch == 21) {
            while (used) {
                do { --used; } while (used && (line[used] & 0xc0) == 0x80);
                fputs("\b \b", stderr);
                if (ch != 21) break;
            }
            continue;
        }
        if (ch < 32 && ch != '\t') continue;
        if (used + 2 >= capacity) {
            char *grown = PyMem_RawRealloc(line, capacity * 2);
            if (!grown) { PyMem_RawFree(line); return 0; }
            capacity *= 2;
            line = grown;
        }
        line[used++] = (char)ch;
        fputc(ch, stderr);
    }
    line[used] = 0;
    return line;
}

__attribute__((constructor))
static void enable_python_input(void) {
    if (&PyOS_ReadlineFunctionPointer && !PyOS_ReadlineFunctionPointer &&
        PyMem_RawRealloc && PyMem_RawFree)
        PyOS_ReadlineFunctionPointer = python_line;
}
