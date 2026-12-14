#pragma once
#include <sys/types.h>
#include <termios.h>
#include <sys/ioctl.h>
#ifdef __cplusplus
extern "C" {
#endif
int login_tty(int);
pid_t forkpty(int *, char *, const struct termios *, const struct winsize *);
/* Anonymous PTY, initially raw when the modes are omitted. Pass NULL for the optional device pathname. */
int openpty(int *, int *, char *, const struct termios *, const struct winsize *);
#ifdef __cplusplus
}
#endif
