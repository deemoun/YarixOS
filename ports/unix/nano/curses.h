#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdio.h>
#define TRUE 1
#define FALSE 0
#define OK 0
#define ERR (-1)
typedef unsigned int chtype;
typedef struct {
    int h, w, y, x, row, col, attr, delay;
} WINDOW;
extern WINDOW *stdscr;
extern int COLS, LINES;
#define A_NORMAL 0
#define A_REVERSE 1
#define A_BOLD 2
#define A_ITALIC 4
enum {
    KEY_DOWN = 258,
    KEY_UP,
    KEY_LEFT,
    KEY_RIGHT,
    KEY_HOME,
    KEY_BACKSPACE,
    KEY_F0,
    KEY_DC = 330,
    KEY_IC,
    KEY_EOL,
    KEY_SF,
    KEY_SR,
    KEY_NPAGE = 338,
    KEY_PPAGE,
    KEY_ENTER = 343,
    KEY_A1 = 348,
    KEY_A3,
    KEY_B2,
    KEY_C1,
    KEY_C3,
    KEY_BTAB,
    KEY_BEG,
    KEY_CANCEL,
    KEY_END = 360,
    KEY_SBEG = 378,
    KEY_SCANCEL,
    KEY_SDC,
    KEY_SEND = 386,
    KEY_SHOME = 391,
    KEY_SIC,
    KEY_SLEFT,
    KEY_SNEXT = 396,
    KEY_SPREVIOUS = 398,
    KEY_SRIGHT = 402,
    KEY_SSUSPEND,
    KEY_SUSPEND = 407,
    KEY_MAX = 511
};
#define KEY_F(n) (KEY_F0 + (n))
#define getyx(w, a, b) ((a) = (w)->row, (b) = (w)->col)
#define getmaxyx(win, a, b) ((a) = (win)->h, (b) = (win)->w)
#define getmaxx(win) ((win)->w)
#define getmaxy(win) ((win)->h)
#define getcurx(win) ((win)->col)
#define getcury(win) ((win)->row)
#define getbegy(win) ((win)->y)
#define getbegx(win) ((win)->x)
WINDOW *initscr(void), *newwin(int, int, int, int);
int endwin(void), isendwin(void), delwin(WINDOW *), wgetch(WINDOW *), ungetch(int), doupdate(void);
int wmove(WINDOW *, int, int), waddch(WINDOW *, chtype), waddnstr(WINDOW *, const char *, int),
    wprintw(WINDOW *, const char *, ...);
int wclrtoeol(WINDOW *), wrefresh(WINDOW *), wnoutrefresh(WINDOW *), wredrawln(WINDOW *, int, int),
    wscrl(WINDOW *, int);
int wattron(WINDOW *, int), wattroff(WINDOW *, int), nodelay(WINDOW *, bool),
    keypad(WINDOW *, bool), scrollok(WINDOW *, bool);
int beep(void), curs_set(int), raw(void), noecho(void), nonl(void), cbreak(void);
#define waddstr(w, s) waddnstr(w, s, -1)
#define mvwaddch(w, y, x, c) (wmove(w, y, x), waddch(w, c))
#define mvwaddstr(w, y, x, s) (wmove(w, y, x), waddstr(w, s))
#define mvwaddnstr(w, y, x, s, n) (wmove(w, y, x), waddnstr(w, s, n))
#define mvwprintw(w, y, x, ...) (wmove(w, y, x), wprintw(w, __VA_ARGS__))
enum {
    COLOR_BLACK,
    COLOR_RED,
    COLOR_GREEN,
    COLOR_YELLOW,
    COLOR_BLUE,
    COLOR_MAGENTA,
    COLOR_CYAN,
    COLOR_WHITE
};
#define COLORS 8
#define COLOR_PAIR(n) ((n) << 8)
#define refresh() wrefresh(stdscr)
int has_colors(void), start_color(void), init_pair(short, short, short), halfdelay(int);
