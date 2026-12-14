#include <sys/socket.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <sys/select.h>
#include <spawn.h>
#include <poll.h>
#include <unistd.h>
#include <errno.h>
#include <stdio.h>
#include <string.h>
#define CHECK(e)                                                                                   \
    do {                                                                                           \
        if (!(e)) {                                                                                \
            printf("FAIL line %d errno %d\n", __LINE__, errno);                                    \
            return 1;                                                                              \
        }                                                                                          \
    } while (0)
int main(int argc, char **argv) {
    if (argc == 2)
        return write(1, "ok", 2) == 2 ? 0 : 1;
    struct sockaddr_un addr = {AF_UNIX, "\0yarix\0test"};
    struct sockaddr *p = (struct sockaddr *)&addr;
    socklen_t n = offsetof(struct sockaddr_un, sun_path) + 11;
    int s = socket(AF_UNIX, SOCK_STREAM | SOCK_NONBLOCK, 0), d = dup(s);
    CHECK(d >= 0 && bind(s, p, n) == 0 && listen(d, 2) == 0);
    int collision = socket(AF_UNIX, SOCK_STREAM, 0);
    CHECK(collision >= 0 && bind(collision, p, n) == -1 && errno == EADDRINUSE);
    close(collision);
    CHECK(accept(s, NULL, NULL) == -1 && errno == EAGAIN);
    int c = socket(AF_UNIX, SOCK_STREAM, 0);
    CHECK(c >= 0 && connect(c, p, n) == 0);
    struct pollfd ev = {s, POLLIN, 0};
    CHECK(poll(&ev, 1, 100) == 1 && (ev.revents & POLLIN));
    int f = accept(d, NULL, NULL);
    CHECK(f >= 0 && write(c, "A", 1) == 1);
    fd_set r;
    FD_ZERO(&r);
    FD_SET(f, &r);
    struct timeval t = {0, 100000};
    CHECK(select(f + 1, &r, NULL, NULL, &t) == 1 && FD_ISSET(f, &r));
    char b[3] = {0};
    CHECK(read(f, b, 1) == 1 && *b == 'A');
    CHECK(write(f, "B", 1) == 1 && read(c, b, 1) == 1 && *b == 'B');
    close(c);
    close(f);
    close(s);
    close(d);
    FD_ZERO(&r);
    FD_SET(f, &r);
    CHECK(select(f + 1, &r, NULL, NULL, &t) == -1 && errno == EBADF);
    struct timeval bad = {0, 1000000};
    CHECK(select(0, NULL, NULL, NULL, &bad) == -1 && errno == EINVAL);
    int ends[2];
    CHECK(pipe(ends) == 0);
    FD_ZERO(&r);
    FD_SET(ends[0], &r);
    struct timeval short_wait = {0, 1000};
    CHECK(select(ends[0] + 1, &r, NULL, NULL, &short_wait) == 0 && !FD_ISSET(ends[0], &r));
    posix_spawn_file_actions_t actions;
    CHECK(!posix_spawn_file_actions_init(&actions));
    CHECK(!posix_spawn_file_actions_adddup2(&actions, ends[1], 1));
    CHECK(!posix_spawn_file_actions_addclose(&actions, ends[0]));
    CHECK(!posix_spawn_file_actions_addclose(&actions, ends[1]));
    char *args[] = {"unixcheck", "child", NULL};
    pid_t pid;
    int rc = posix_spawnp(&pid, "unixcheck", &actions, NULL, args, environ);
    if (rc)
        printf("spawn error %d\n", rc);
    CHECK(!rc);
    posix_spawn_file_actions_destroy(&actions);
    close(ends[1]);
    int status;
    CHECK(waitpid(pid, &status, 0) == pid && WIFEXITED(status) && !WEXITSTATUS(status));
    CHECK(read(ends[0], b, 2) == 2 && !strcmp(b, "ok") && read(ends[0], b, 1) == 0);
    close(ends[0]);
    puts("UNIX PASS");
    return 0;
}
