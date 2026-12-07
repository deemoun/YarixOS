#include <fcntl.h>
#include <unistd.h>

/* Create a new destination. O_EXCL also protects against copying a file onto itself. */
int main(int argc, char **argv) {
    if (argc != 3) {
        const char usage[] = "usage: copy SOURCE NEW_DESTINATION\n";
        write(STDERR_FILENO, usage, sizeof usage - 1);
        return 2;
    }
    int src = open(argv[1], O_RDONLY);
    if (src < 0) return 1;
    int dst = open(argv[2], O_WRONLY | O_CREAT | O_EXCL, 0644);
    if (dst < 0) {
        close(src);
        return 1;
    }
    char buffer[4096];
    ssize_t n;
    int failed = 0;
    while ((n = read(src, buffer, sizeof buffer)) > 0) {
        for (ssize_t off = 0; off < n;) {
            ssize_t written = write(dst, buffer + off, n - off);
            if (written <= 0) { failed = 1; break; }
            off += written;
        }
        if (failed) break;
    }
    if (close(dst) < 0) failed = 1;
    if (close(src) < 0) failed = 1;
    return failed || n < 0;
}
