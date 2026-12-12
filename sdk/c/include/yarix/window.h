#ifndef YARIX_WINDOW_H
#define YARIX_WINDOW_H
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct YarixWindow YarixWindow;
enum YarixEventKind { YARIX_RESIZE=1, YARIX_FRAME, YARIX_CLOSE, YARIX_FOCUS,
    YARIX_MOTION, YARIX_BUTTON, YARIX_SCROLL, YARIX_KEY, YARIX_LEAVE, YARIX_THEME, YARIX_CLIPBOARD, YARIX_DROP, YARIX_FILES };
enum YarixTheme { YARIX_LIGHT, YARIX_DARK, YARIX_CLASSIC };
typedef struct {
    uint32_t kind;
    int32_t x, y, a, b;
    uint32_t mods, text;
} YarixEvent;
/* Call from one UI thread. title must be a NUL-terminated UTF-8 string. */
YarixWindow *yarix_window_open(const char *title, uint32_t width, uint32_t height);
/* Subscribe to the current appearance and updates. YARIX_THEME.a is a YarixTheme. */
int yarix_window_watch_theme(YarixWindow *window);
/* Request text on focus. Clipboard and drop payloads live until the next event. */
int yarix_window_request_clipboard(YarixWindow *);
int yarix_window_copy(YarixWindow *, const char *text, uint32_t bytes, uint32_t kind);
const char *yarix_window_payload(YarixWindow *);
int yarix_screen_size(int32_t *width, int32_t *height);
/* Poll this owned fd for readability, then drain yarix_window_event. Close it with close(). */
int yarix_window_event_fd(const YarixWindow *window);
/* Request borderless fullscreen, or restore windowed mode. Returns 0 on success. */
int yarix_window_set_fullscreen(YarixWindow *window, int on);
void yarix_window_close(YarixWindow *window);
/* 1 = event, 0 = no pending event, -1 = error. wait != 0 blocks until an event.
   Resize: x/y = dimensions, a = fullscreen. Focus: a = focused. Button: a = left/right/middle/
   back/forward (0..4), b = pressed. Scroll: a/b = pixel deltas. Key: a = Unicode
   or Qt special-key code, b = release/press/repeat (0..2), text = Unicode or 0.
   Modifier bits: Shift=1, Ctrl=2, Alt=4, Logo=8, AltGr=16, CapsLock=32. */
int yarix_window_event(YarixWindow *window, YarixEvent *out, int wait);
/* Full frame of premultiplied ARGB32, stride in pixels, dimensions from RESIZE.
   1 = committed, 0 = wait for FRAME or RESIZE and retry, -1 = error. */
int yarix_window_present(YarixWindow *window, const uint32_t *pixels,
                         uint32_t width, uint32_t height, uint32_t stride);
#ifdef __cplusplus
}
#endif
#endif
