#pragma once
#define TIOCGWINSZ 0x5413UL
struct winsize { unsigned short ws_row, ws_col, ws_xpixel, ws_ypixel; };
int ioctl(int, unsigned long, ...);
