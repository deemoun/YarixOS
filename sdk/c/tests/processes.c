#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <spawn.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <termios.h>
#include <unistd.h>

#define CHECK(e) do { if (!(e)) return __LINE__; } while (0)
static int child(void) {
    char c;
    CHECK(!isatty(0) && errno == ENOTTY);
    struct termios modes;
    CHECK(tcgetattr(0, &modes) < 0 && errno == ENOTTY);
    CHECK(read(0, &c, 1) == 1 && c == 'b');
    CHECK(read(47, &c, 1) == 1 && c == 'c');
    CHECK(read(48, &c, 1) < 0 && errno == EBADF);
    CHECK(write(1, "O", 1) == 1 && write(2, "E", 1) == 1);
    return 37;
}

int main(int argc, char **argv) {
    if (argc == 2 && argv[1][0] == 'b') {
        char c;
        return read(0, &c, 1) == 1 && c == '!' ? 0 : 1;
    }
    if (argc == 2) return child();
    if (argc == 3) {
        struct termios old, raw;
        struct winsize w;
        CHECK(isatty(0) && tcgetattr(0, &old) == 0);
        CHECK(ioctl(0, TIOCGWINSZ, &w) == 0 && w.ws_col && w.ws_row);
        raw = old;
        cfmakeraw(&raw);
        CHECK(tcsetattr(0, TCSANOW, &raw) == 0);
        CHECK(write(1, "tty-ready\n", 10) == 10);
        struct pollfd input = {0, POLLPRI, 0};
        CHECK(poll(&input, 1, 5000) == 1 && (input.revents & POLLPRI));
        CHECK(ioctl(0, TIOCGWINSZ, &w) == 0 && w.ws_col == 117 && w.ws_row == 43);
        CHECK(write(1, "resized\n", 8) == 8);
        input.events = POLLIN;
        CHECK(poll(&input, 1, 5000) == 1 && (input.revents & POLLIN));
        char c;
        CHECK(read(0, &c, 1) == 1 && c == 'K');
        CHECK(tcsetattr(0, TCSANOW, &old) == 0);
        return 0;
    }
    int in[2], out[2], err[2], status;
    pid_t pid;
    CHECK(pipe(in) == 0 && pipe(out) == 0 && pipe(err) == 0);
    struct pollfd p = {in[0], POLLIN, 0};
    CHECK(poll(&p, 1, 10) == 0);
    CHECK(write(in[1], "abc", 3) == 3);
    char c;
    CHECK(read(in[0], &c, 1) == 1 && c == 'a');
    CHECK(poll(&p, 1, 0) == 1 && (p.revents & POLLIN));
    CHECK(dup2(in[0], 47) == 47 && dup2(in[0], 48) == 48);
    CHECK(fcntl(48, F_SETFD, FD_CLOEXEC) == 0 && fcntl(48, F_GETFD) == FD_CLOEXEC);
    posix_spawn_file_actions_t a;
    CHECK(posix_spawn_file_actions_init(&a) == 0);
    CHECK(posix_spawn_file_actions_adddup2(&a, in[0], 0) == 0);
    CHECK(posix_spawn_file_actions_adddup2(&a, out[1], 1) == 0);
    CHECK(posix_spawn_file_actions_adddup2(&a, err[1], 2) == 0);
    CHECK(posix_spawn_file_actions_addclose(&a, in[1]) == 0);
    char *args[] = {"custom-name", "child", 0};
    CHECK(posix_spawn(&pid, "./processes", &a, 0, args, environ) == 0);
    CHECK(posix_spawn_file_actions_destroy(&a) == 0);
    CHECK(close(out[1]) == 0 && close(err[1]) == 0);
    CHECK(read(out[0], &c, 1) == 1 && c == 'O');
    CHECK(read(err[0], &c, 1) == 1 && c == 'E');
    CHECK(waitpid(-1, &status, 0) == pid && WIFEXITED(status) && WEXITSTATUS(status) == 37);
    CHECK(waitpid(pid, &status, WNOHANG) == -1 && errno == ECHILD);
    char *shell[] = {"sh", "-c", "echo redirected", 0};
    CHECK(posix_spawn_file_actions_init(&a) == 0);
    CHECK(posix_spawn_file_actions_addopen(&a, 1, "spawn-output", O_CREAT|O_TRUNC|O_WRONLY, 0644) == 0);
    CHECK(posix_spawn(&pid, "/bin/sh", &a, 0, shell, environ) == 0);
    CHECK(posix_spawn_file_actions_destroy(&a) == 0);
    CHECK(waitpid(pid, &status, 0) == pid && WEXITSTATUS(status) == 0);
    int file = open("spawn-output", O_RDONLY);
    CHECK(file >= 0 && read(file, &c, 1) == 1 && c == 'r' && close(file) == 0);
    CHECK(posix_spawn_file_actions_init(&a) == 0);
    CHECK(posix_spawn_file_actions_adddup2(&a, in[0], 0) == 0);
    char *blocked[] = {"processes", "block", 0};
    CHECK(posix_spawn(&pid, "./processes", &a, 0, blocked, environ) == 0);
    CHECK(posix_spawn_file_actions_destroy(&a) == 0);
    CHECK(waitpid(pid, &status, WNOHANG) == 0);
    CHECK(write(in[1], "!", 1) == 1);
    CHECK(waitpid(pid, &status, 0) == pid && WEXITSTATUS(status) == 0);
    int writer = dup(in[1]);
    CHECK(close(in[1]) == 0 && poll(&p, 1, 0) == 0);
    CHECK(close(writer) == 0 && poll(&p, 1, 100) == 1 && (p.revents & POLLHUP));
    CHECK(read(in[0], &c, 1) == 0);
    return 0;
}
