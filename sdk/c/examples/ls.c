#include <dirent.h>
#include <errno.h>
#include <unistd.h>

static int print_name(const char *s) {
    size_t len = 0;
    while (s[len]) ++len;
    while (len) {
        ssize_t n = write(STDOUT_FILENO, s, len);
        if (n <= 0) return -1;
        s += n;
        len -= n;
    }
    return write(STDOUT_FILENO, "\n", 1) == 1 ? 0 : -1;
}

int main(int argc, char **argv) {
    if (argc > 2) {
        const char usage[] = "usage: ls [directory]\n";
        write(STDERR_FILENO, usage, sizeof usage - 1);
        return 2;
    }
    DIR *dir = opendir(argc == 2 ? argv[1] : ".");
    if (!dir) {
        const char msg[] = "ls: cannot open directory\n";
        write(STDERR_FILENO, msg, sizeof msg - 1);
        return 1;
    }
    int failed = 0;
    for (;;) {
        errno = 0;
        struct dirent *entry = readdir(dir);
        if (!entry) { failed = errno != 0; break; }
        if (entry->d_name[0] != '.' && print_name(entry->d_name) < 0) {
            failed = 1;
            break;
        }
    }
    return closedir(dir) < 0 || failed;
}
