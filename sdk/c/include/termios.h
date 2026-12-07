#pragma once
typedef unsigned int tcflag_t;
typedef unsigned char cc_t;
#define NCCS 2
#define VMIN 0
#define VTIME 1
#define ISIG 1
#define ICANON 2
#define ECHO 8
#define TCSANOW 0
struct termios {
    tcflag_t c_iflag, c_oflag, c_cflag, c_lflag;
    cc_t c_cc[NCCS];
};
int tcgetattr(int, struct termios *);
int tcsetattr(int, int, const struct termios *);
void cfmakeraw(struct termios *);
