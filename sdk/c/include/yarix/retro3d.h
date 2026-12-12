#ifndef YARIX_RETRO3D_H
#define YARIX_RETRO3D_H
/* Include in one translation unit. Define S3L_PIXEL_FUNCTION before inclusion. */
#include <yarix/window.h>
#include <poll.h>
#include <unistd.h>
#include <stdlib.h>
#ifndef S3L_RESOLUTION_X
#define S3L_RESOLUTION_X 320
#define S3L_RESOLUTION_Y 200
#endif
#ifndef S3L_Z_BUFFER
#define S3L_Z_BUFFER 1
#endif
#ifndef S3L_NEAR_CROSS_STRATEGY
#define S3L_NEAR_CROSS_STRATEGY 2
#endif
#include <yarix/small3dlib.h>

/* Set while paused to sleep until input or resize. */
static int retro_paused;
static uint32_t retro_pixels[S3L_RESOLUTION_Y][S3L_RESOLUTION_X];

#ifndef _STRUCT_TIMESPEC
#define _STRUCT_TIMESPEC
struct timespec { long tv_sec, tv_nsec; };
#endif
extern int clock_gettime(int, struct timespec *);
static uint64_t retro_ms(void) {
    struct timespec t = {0};
    clock_gettime(1, &t);
    return t.tv_sec * 1000ULL + t.tv_nsec / 1000000;
}

/* Nearest-neighbour letterboxing. Resize only the presentation buffer. */
static void retro_scale(uint32_t *out, int w, int h) {
    const int rw = S3L_RESOLUTION_X, rh = S3L_RESOLUTION_Y;
    int dw = w, dh = w * rh / rw;
    if (dh > h) { dh = h; dw = h * rw / rh; }
    for (int y = 0; y < dh; ++y) {
        uint32_t *dst = out + ((h-dh)/2+y)*w + (w-dw)/2;
        const uint32_t *src = retro_pixels[y*rh/dh];
        for (int x = 0; x < dw; ++x) dst[x] = src[x*rw/dw];
    }
}

/* Frame draws into retro_pixels. Input receives raw window events.
   The compositor and monotonic deadline must both permit the next frame. */
static int retro_run(const char *title, void (*frame)(unsigned ms),
                     void (*input)(YarixEvent)) {
    int w = S3L_RESOLUTION_X, h = S3L_RESOLUTION_Y;
    if (w <= 512 && h <= 320) { w *= 2; h *= 2; }
    YarixWindow *win = yarix_window_open(title, w, h);
    if (!win) return 1;
    int dirty = 1;
    int result = 1, ready = 1, active = 1, full = 0;
    struct pollfd fd = {yarix_window_event_fd(win), POLLIN, 0};
    uint32_t *screen = malloc(w*h*sizeof(*screen));
    uint64_t last = retro_ms(), next = last;
    if (fd.fd < 0 || !screen) goto done;
    int clear = 1;
    for (;;) {
        YarixEvent e;
        int rc;
        while ((rc = yarix_window_event(win, &e, 0)) > 0) {
            if (e.kind == YARIX_CLOSE || (e.kind == YARIX_KEY && e.a == 0x1000000 && e.b)) {
                result = 0;
                goto done;
            }
            if (e.kind == YARIX_RESIZE) {
                if (e.x < 1 || e.y < 1 || e.x > 8192 || e.y > 8192) goto done;
                w = e.x; h = e.y; full = e.a;
                free(screen);
                screen = malloc(w*h*sizeof(*screen));
                if (!screen) goto done;
                clear = dirty = ready = 1;
            }
            if (e.kind == YARIX_FRAME) ready = 1;
            if (e.kind == YARIX_FOCUS) {
                active = e.a;
                last = next = retro_ms();
            }
            if (e.kind == YARIX_KEY && e.a == 0x100003a && e.b == 1)
                yarix_window_set_fullscreen(win, !full);
            if (e.kind == YARIX_KEY || e.kind == YARIX_BUTTON) dirty = 1;
            if (input) input(e);
        }
        if (rc < 0) break;
        uint64_t now = retro_ms();
        int draw = active && ready && (!retro_paused || dirty);
        if (draw && now >= next) {
            S3L_newFrame();
            frame(now-last > 100 ? 100 : (unsigned)(now-last));
            last = now;
            next = now + 33;
            if (clear) {
                for (int i=0; i<w*h; ++i) screen[i] = 0xff000000;
                clear = 0;
            }
            const uint32_t *pixels = &retro_pixels[0][0];
            if (w != S3L_RESOLUTION_X || h != S3L_RESOLUTION_Y) {
                retro_scale(screen,w,h);
                pixels = screen;
            }
            if (yarix_window_present(win,pixels,w,h,w) < 0) break;
            dirty = ready = 0;
            continue;
        }
        if (poll(&fd,1,draw ? (int)(next-now) : -1) < 0 ||
            (fd.revents & (POLLERR|POLLHUP|POLLNVAL))) break;
    }
done:
    free(screen);
    if (fd.fd >= 0) close(fd.fd);
    yarix_window_close(win);
    return result;
}
#endif
