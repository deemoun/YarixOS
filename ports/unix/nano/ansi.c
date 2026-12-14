/* GNU nano uses one full-width window per horizontal screen region.
 * Batch ANSI writes until refresh/input so redraws don't cost a syscall per cell. */
#include "curses.h"
#include <poll.h>
#include <wchar.h>
static int timeout_ms = -1;
static struct {
    short fg, bg;
} pairs[256];
int has_colors(void) { return TRUE; }
int start_color(void) { return OK; }
int init_pair(short p, short fg, short bg) {
    if (p <= 0 || p >= 256 || fg < -1 || fg >= COLORS || bg < -1 || bg >= COLORS)
        return ERR;
    pairs[p].fg = fg;
    pairs[p].bg = bg;
    return OK;
}
int halfdelay(int tenths) {
    if (tenths < 1 || tenths > 255)
        return ERR;
    timeout_ms = 100 * tenths;
    return OK;
}
#include <termios.h>
#include <sys/ioctl.h>
#include <stdlib.h>
#include <string.h>
#include <stdarg.h>
#include <unistd.h>

int COLS = 80, LINES = 24;
static WINDOW screen;
WINDOW *stdscr = &screen;
static bool ended = true;
static int pending = ERR;
static char buffer[4096];
static size_t used;
int doupdate(void) {
    size_t n = 0;
    while (n < used) {
        ssize_t k = write(1, buffer + n, used - n);
        if (k <= 0) {
            used = 0;
            return ERR;
        }
        n += k;
    }
    used = 0;
    return OK;
}
static void send_text(const char *s, size_t len) {
    while (len) {
        if (used == sizeof buffer)
            doupdate();
        size_t n = sizeof buffer - used;
        if (n > len)
            n = len;
        memcpy(buffer + used, s, n);
        used += n;
        s += n;
        len -= n;
    }
}
static void emit(const char *s) { send_text(s, strlen(s)); }
static void sequence(const char *fmt, int a, int b) {
    char buf[64];
    snprintf(buf, sizeof buf, fmt, a, b);
    emit(buf);
}
WINDOW *initscr(void) {
    struct winsize sz;
    if (!ioctl(0, TIOCGWINSZ, &sz) && sz.ws_col && sz.ws_row) {
        COLS = sz.ws_col;
        LINES = sz.ws_row;
    }
    screen = (WINDOW){.w = COLS, .h = LINES};
    ended = false;
    emit("\033[?1049h\033[2J\033[H");
    return stdscr;
}
int endwin(void) {
    ended = true;
    emit("\033[0m\033[?25h\033[?1049l");
    return doupdate();
}
int isendwin(void) { return ended; }
WINDOW *newwin(int h, int w, int y, int x) {
    WINDOW *v = calloc(1, sizeof *v);
    if (v)
        *v = (WINDOW){.h = h ? h : LINES - y, .w = w ? w : COLS - x, .y = y, .x = x};
    return v;
}
int delwin(WINDOW *v) {
    if (v != stdscr)
        free(v);
    return OK;
}
int wmove(WINDOW *v, int y, int x) {
    if (x < 0 || y < 0 || x >= v->w || y >= v->h)
        return ERR;
    v->row = y;
    v->col = x;
    sequence("\033[%d;%dH", v->y + y + 1, v->x + x + 1);
    return OK;
}
int waddnstr(WINDOW *v, const char *s, int n) {
    size_t count = n < 0 ? strlen(s) : strnlen(s, n);
    size_t pos = 0;
    while (pos < count) {
        wchar_t wc;
        mbstate_t state = {0};
        size_t bytes = mbrtowc(&wc, s + pos, count - pos, &state);
        if (bytes == (size_t)-2 || !bytes)
            break;
        int cells = bytes == (size_t)-1 ? -1 : wcwidth(wc);
        if (cells < 0) {
            if (v->col >= v->w)
                break;
            send_text(s, pos);
            emit("?");
            s += pos + 1;
            count -= pos + 1;
            pos = 0;
            ++v->col;
            continue;
        }
        if (cells > v->w - v->col)
            break;
        v->col += cells;
        pos += bytes;
    }
    send_text(s, pos);
    return OK;
}
int waddch(WINDOW *v, chtype c) {
    char b = (char)c;
    return waddnstr(v, &b, 1);
}
int wprintw(WINDOW *v, const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    char b[1024];
    vsnprintf(b, sizeof b, fmt, ap);
    va_end(ap);
    return waddstr(v, b);
}
int wclrtoeol(WINDOW *v) {
    if (v->col < v->w)
        emit("\033[K");
    return OK;
}
int wattron(WINDOW *v, int attr) {
    unsigned pair = (attr >> 8) & 255;
    if (pair) {
        int fg = pairs[pair].fg, bg = pairs[pair].bg;
        sequence("\033[%d;%dm", fg < 0 ? 39 : 30 + fg, bg < 0 ? 49 : 40 + bg);
        v->attr &= ~0xff00;
    }
    if (attr & A_ITALIC)
        emit("\033[3m");
    v->attr |= attr;
    if (attr & A_REVERSE)
        emit("\033[7m");
    if (attr & A_BOLD)
        emit("\033[1m");
    return OK;
}
int wattroff(WINDOW *v, int attr) {
    v->attr &= ~attr;
    emit("\033[0m");
    return wattron(v, v->attr);
}
int wscrl(WINDOW *v, int n) {
    sequence("\033[%d;%dr", v->y + 1, v->y + v->h);
    sequence(n > 0 ? "\033[%dS" : "\033[%dT", abs(n), 0);
    emit("\033[r");
    return wmove(v, v->row, v->col);
}
int wnoutrefresh(WINDOW *v) { return wmove(v, v->row, v->col); }
int wrefresh(WINDOW *v) {
    wnoutrefresh(v);
    return doupdate();
}
int wredrawln(WINDOW *v, int y, int n) { return wmove(v, y, 0); }
int curs_set(int on) {
    emit(on ? "\033[?25h" : "\033[?25l");
    return OK;
}
int beep(void) {
    emit("\a");
    return doupdate();
}
int nodelay(WINDOW *v, bool on) {
    v->delay = on;
    return OK;
}
int wgetch(WINDOW *v) {
    if (pending != ERR) {
        int c = pending;
        pending = ERR;
        return c;
    }
    doupdate();
    struct pollfd p = {0, POLLIN, 0};
    if ((v->delay || timeout_ms >= 0) && poll(&p, 1, v->delay ? 0 : timeout_ms) <= 0)
        return ERR;
    unsigned char c;
    return read(0, &c, 1) == 1 ? c : ERR;
}
int ungetch(int c) {
    if (pending != ERR)
        return ERR;
    pending = c;
    return OK;
}
int napms(int n) { return poll(NULL, 0, n); }
int raw(void) {
    timeout_ms = -1;
    struct termios t;
    if (tcgetattr(0, &t))
        return ERR;
    cfmakeraw(&t);
    return tcsetattr(0, TCSANOW, &t);
}
/* Input is already unbuffered, without local echo. nano parses escapes. */
int noecho(void) { return OK; }
int nonl(void) { return OK; }
int keypad(WINDOW *v, bool on) { return OK; }
int scrollok(WINDOW *v, bool on) { return OK; }
