// Native compositor frontend for libmpv's software renderer.
#include <libmpv/client.h>
#include <libmpv/render.h>
#include <libmpv/stream_cb.h>
#include <sys/stat.h>
#include <yarix/window.h>
#include <fcntl.h>
#include <poll.h>
#include <spawn.h>
#include <stdint.h>
#include <stdarg.h>
#include <string.h>
#include <yarix/log.h>
#include <stdlib.h>
#include <stdio.h>
#include <unistd.h>

static void diagnostic(const char *format, ...)
{
    char line[256];
    va_list ap;
    va_start(ap, format);
    vsnprintf(line, sizeof(line), format, ap);
    va_end(ap);
    yarix_debug_write(line, strlen(line));
}

// The native file ABI supplies both 64-bit seeking and the guest's stat layout.
static int64_t read_media(void *cookie, char *buf, uint64_t len)
{
    return read((int)(intptr_t)cookie, buf, len);
}
static int64_t seek_media(void *cookie, int64_t offset)
{
    return lseek((int)(intptr_t)cookie, offset, SEEK_SET);
}
static int64_t size_media(void *cookie)
{
    struct stat st;
    return fstat((int)(intptr_t)cookie, &st) == 0 ? st.st_size : MPV_ERROR_GENERIC;
}
static void close_media(void *cookie) { close((int)(intptr_t)cookie); }
static int open_media(void *path, char *uri, mpv_stream_cb_info *info)
{
    (void)uri;
    int fd = open(path, O_RDONLY);
    if (fd < 0) return MPV_ERROR_LOADING_FAILED;
    *info = (mpv_stream_cb_info){.cookie = (void *)(intptr_t)fd, .read_fn = read_media,
        .seek_fn = seek_media, .size_fn = size_media, .close_fn = close_media};
    return 0;
}

struct player {
    mpv_handle *mpv;
    mpv_render_context *renderer;
    YarixWindow *window;
    int wake[2];
    uint32_t *pixels;
    int size[2];
    int dirty;
    int paused;
    double percent;
    int elapsed, duration, fullscreen;
    int click_x, click_y;
    int64_t click_time;
};

static void wake(void *opaque)
{
    struct player *p = opaque;
    char byte = 1;
    // A full nonblocking pipe already has a pending wakeup.
    (void)write(p->wake[1], &byte, 1);
}

enum { BAR_HEIGHT = 32, PLAY_WIDTH = 40, TRACK_END = 12 };

static int has_controls(const struct player *p)
{
    return p->size[0] >= 96 && p->size[1] > BAR_HEIGHT;
}

// Three columns of five pixels per glyph, scaled 2x for the transport clock.
static void clock_text(struct player *p, int x, const char *text)
{
    static const unsigned char glyphs[][5] = {
        {7,5,5,5,7},{2,6,2,2,7},{7,1,7,4,7},{7,1,7,1,7},{5,5,7,1,1},
        {7,4,7,1,7},{7,4,7,5,7},{7,1,1,1,1},{7,5,7,5,7},{7,5,7,1,7},
        {0,2,0,2,0},{1,1,2,4,4},{0,0,7,0,0}
    };
    int top = p->size[1] - BAR_HEIGHT / 2 - 5;
    for (; *text; text++, x += 8) {
        if (*text == ' ') continue;
        int g = *text == ':' ? 10 : *text == '/' ? 11 : *text == '-' ? 12 : *text - '0';
        for (int y = 0; y < 10; y++)
            for (int col = 0; col < 6; col++)
                if (glyphs[g][y/2] & (4 >> (col/2)))
                    p->pixels[(size_t)(top + y) * p->size[0] + x + col] = 0xffe5edf2;
    }
}

static void format_time(char *buf, size_t size, int seconds)
{
    if (seconds < 0) snprintf(buf, size, "--:--");
    else if (seconds >= 3600) snprintf(buf, size, "%d:%02d:%02d", seconds/3600, seconds/60%60, seconds%60);
    else snprintf(buf, size, "%d:%02d", seconds/60, seconds%60);
}

// Use the same track geometry for painting and hit testing.
static int track_end(const struct player *p, char clock[48])
{
    char elapsed[20], duration[20];
    format_time(elapsed, sizeof(elapsed), p->elapsed);
    format_time(duration, sizeof(duration), p->duration);
    snprintf(clock, 48, "%s / %s", elapsed, duration);
    int end = p->size[0] - TRACK_END - 8 * (int)strlen(clock) - 8;
    if (end >= PLAY_WIDTH + 20) return end;
    clock[0] = 0;
    return p->size[0] - TRACK_END;
}

static void transport(struct player *p)
{
    int w = p->size[0], top = p->size[1] - BAR_HEIGHT;
    char clock[48];
    int end = track_end(p, clock);
    int progress = PLAY_WIDTH + (int)((end - PLAY_WIDTH) * p->percent / 100.0);
    for (int y = 0; y < BAR_HEIGHT; ++y) {
        uint32_t *row = p->pixels + (size_t)(top + y) * w;
        for (int x = 0; x < w; ++x) row[x] = 0xff182634;
        int dy = y - BAR_HEIGHT / 2;
        if (dy >= -7 && dy <= 7) {
            for (int x = 14; x <= 26; ++x) {
                int inside = p->paused ? x - 14 <= 12 - (dy < 0 ? -dy : dy) * 3 / 2
                                       : x < 18 || x >= 23;
                if (inside) row[x] = 0xffe5edf2;
            }
        }
        if (dy >= -2 && dy <= 2)
            for (int x = PLAY_WIDTH; x <= end; ++x)
                row[x] = x <= progress ? 0xff48cebc : 0xff738190;
    }
    clock_text(p, end + 8, clock);
}

static void toggle_pause(struct player *p)
{
    const char *cmd[] = {"cycle", "pause", NULL};
    mpv_command_async(p->mpv, 0, cmd);
}

static int draw(struct player *p)
{
    size_t stride = (size_t)p->size[0] * sizeof(*p->pixels);
    int viewport[2] = {p->size[0], p->size[1] - (has_controls(p) ? BAR_HEIGHT : 0)};
    mpv_render_param params[] = {
        {MPV_RENDER_PARAM_SW_SIZE, viewport},
        {MPV_RENDER_PARAM_SW_FORMAT, "bgr0"},
        {MPV_RENDER_PARAM_SW_STRIDE, &stride},
        {MPV_RENDER_PARAM_SW_POINTER, p->pixels}, {0}
    };
    if (mpv_render_context_render(p->renderer, params) < 0)
        return -1;
    for (size_t i = 0; i < (size_t)viewport[0] * viewport[1]; ++i)
        p->pixels[i] |= 0xff000000;
    if (has_controls(p)) transport(p);
    int status = yarix_window_present(p->window, p->pixels, p->size[0], p->size[1], p->size[0]);
    if (status > 0) {
        p->dirty = 0;
        mpv_render_context_report_swap(p->renderer);
    }
    return status;
}

static int play(struct player *p, const char *path, int fd)
{
    if (mpv_stream_cb_add_ro(p->mpv, "yarixfile", (void *)path, open_media) < 0) return 1;
    mpv_observe_property(p->mpv, 2, "pause", MPV_FORMAT_FLAG);
    mpv_observe_property(p->mpv, 3, "percent-pos", MPV_FORMAT_DOUBLE);
    mpv_observe_property(p->mpv, 4, "time-pos", MPV_FORMAT_DOUBLE);
    mpv_observe_property(p->mpv, 5, "duration", MPV_FORMAT_DOUBLE);
    const char *load[] = {"loadfile", "yarixfile://media", NULL};
    if (mpv_command_async(p->mpv, 1, load) < 0)
        return 1;
    struct pollfd fds[] = {{fd, POLLIN, 0}, {p->wake[0], POLLIN, 0}};
    for (;;) {
        char buf[256];
        while (read(p->wake[0], buf, sizeof(buf)) > 0) {}
        for (;;) {
            mpv_event *ev = mpv_wait_event(p->mpv, 0);
            if (ev->event_id == MPV_EVENT_NONE) break;
            if (ev->event_id == MPV_EVENT_PROPERTY_CHANGE) {
                mpv_event_property *prop = ev->data;
                if (ev->reply_userdata == 2 && prop->format == MPV_FORMAT_FLAG)
                    p->paused = *(int *)prop->data;
                if (ev->reply_userdata == 4 || ev->reply_userdata == 5) {
                    double v = prop->format == MPV_FORMAT_DOUBLE ? *(double *)prop->data : -1;
                    int seconds = v >= 0 && v <= 2147483647 ? (int)v : -1;
                    if (ev->reply_userdata == 4) p->elapsed = seconds;
                    else p->duration = seconds;
                }
                if (ev->reply_userdata == 3 && prop->format == MPV_FORMAT_DOUBLE) {
                    double v = *(double *)prop->data;
                    p->percent = v >= 0 && v <= 100 ? v : 0;
                }
                p->dirty = 1;
            }
            if (ev->event_id == MPV_EVENT_LOG_MESSAGE) {
                mpv_event_log_message *msg = ev->data;
                diagnostic("Player [%s] %s", msg->prefix, msg->text);
            }
            if (ev->event_id == MPV_EVENT_PLAYBACK_RESTART) {
                double pos = 0;
                if (mpv_get_property(p->mpv, "time-pos", MPV_FORMAT_DOUBLE, &pos) >= 0)
                    diagnostic("Player: playback at %d ms\n", (int)(pos * 1000));
            }
            if (ev->event_id == MPV_EVENT_SHUTDOWN) return 0;
            if (ev->error < 0) {
                diagnostic("Player: %s\n", mpv_error_string(ev->error));
                return 1;
            }
            if (ev->event_id == MPV_EVENT_END_FILE) {
                mpv_event_end_file *end = ev->data;
                if (end->reason == MPV_END_FILE_REASON_ERROR)
                    diagnostic("Player: %s\n", mpv_error_string(end->error));
                return end->reason == MPV_END_FILE_REASON_ERROR;
            }
        }
        YarixEvent event;
        int result;
        while ((result = yarix_window_event(p->window, &event, 0)) > 0) {
            if (event.kind == YARIX_CLOSE) return 0;
            if (event.kind == YARIX_RESIZE && event.x > 0 && event.y > 0) {
                size_t count = (size_t)event.x * event.y;
                if (count > SIZE_MAX / sizeof(*p->pixels)) return 1;
                uint32_t *next = realloc(p->pixels, count * sizeof(*p->pixels));
                if (!next) return 1;
                p->pixels = next;
                p->fullscreen = event.a;
                p->size[0] = event.x;
                p->size[1] = event.y;
                p->dirty = 1;
            }
            if (event.kind == YARIX_LEAVE || (event.kind == YARIX_FOCUS && !event.a))
                p->click_time = 0;
            if (event.kind == YARIX_BUTTON && event.b) {
                int video = !has_controls(p) || event.y < p->size[1] - BAR_HEIGHT;
                if (event.a != 0 || !video) p->click_time = 0;
                else {
                    int64_t now = mpv_get_time_us(p->mpv);
                    if (p->click_time && now - p->click_time <= 450000 &&
                        abs(event.x - p->click_x) <= 5 && abs(event.y - p->click_y) <= 5) {
                        yarix_window_set_fullscreen(p->window, 1);
                        p->click_time = 0;
                    } else {
                        p->click_time = now;
                        p->click_x = event.x;
                        p->click_y = event.y;
                    }
                }
            }
            if (event.kind == YARIX_BUTTON && event.a == 0 && event.b && has_controls(p)
                && event.y >= p->size[1] - BAR_HEIGHT) {
                if (event.x < PLAY_WIDTH) toggle_pause(p);
                else {
                    char clock[48];
                    int end = track_end(p, clock);
                    if (event.x > end) continue;
                    int width = end - PLAY_WIDTH;
                    int pos = event.x - PLAY_WIDTH;
                    char percent[16];
                    snprintf(percent, sizeof(percent), "%d", (int)(100LL * (pos < width ? pos : width) / width));
                    const char *seek[] = {"seek", percent, "absolute-percent+exact", NULL};
                    mpv_command_async(p->mpv, 0, seek);
                }
            }
            if (event.kind == YARIX_KEY && event.b == 1) {
                const char *seek[] = {"seek", event.a == 0x01000012 ? "-5" : "5", "relative+exact", NULL};
                if (event.a == 0x01000000 && p->fullscreen) yarix_window_set_fullscreen(p->window, 0);
                if (event.a == ' ') toggle_pause(p);
                if (event.a == 0x01000012 || event.a == 0x01000014)
                    mpv_command_async(p->mpv, 0, seek);
            }
        }
        if (result < 0) return 1;
        if (mpv_render_context_update(p->renderer) & MPV_RENDER_UPDATE_FRAME) p->dirty = 1;
        if (p->pixels && p->dirty && draw(p) < 0) return 1;
        if (poll(fds, 2, -1) < 0) return 1;
    }
}

int main(int argc, char **argv)
{
    struct player p = {.wake = {-1, -1}, .duration = -1};
    int status = 1, fd = -1;
    if (argc == 1) {
        char *launcher[] = {"/Applications/Player.app/bin/player-open", NULL};
        pid_t child;
        return yarix_spawn(&child, launcher[0], NULL, launcher, environ, NULL, 1) != 0;
    }
    if (argc != 2 || pipe(p.wake) < 0) return 1;
    for (int i = 0; i < 2; i++)
        if (fcntl(p.wake[i], F_SETFL, O_NONBLOCK) < 0) goto done;
    const char *basename = strrchr(argv[1], '/');
    char title[256];
    snprintf(title, sizeof(title), "Player | Space: pause | Left/Right: seek | %s",
             basename ? basename + 1 : argv[1]);
    p.window = yarix_window_open(title, 640, 360 + BAR_HEIGHT);
    if (!p.window || (fd = yarix_window_event_fd(p.window)) < 0) goto done;
    p.mpv = mpv_create();
    if (!p.mpv || mpv_set_option_string(p.mpv, "vo", "libmpv") < 0 ||
        mpv_set_option_string(p.mpv, "ao", "yarix") < 0 || mpv_initialize(p.mpv) < 0) goto done;
    mpv_request_log_messages(p.mpv, "warn");
    mpv_render_param params[] = {{MPV_RENDER_PARAM_API_TYPE, MPV_RENDER_API_TYPE_SW}, {0}};
    if (mpv_render_context_create(&p.renderer, p.mpv, params) < 0) goto done;
    mpv_set_wakeup_callback(p.mpv, wake, &p);
    mpv_render_context_set_update_callback(p.renderer, wake, &p);
    status = play(&p, argv[1], fd);
done:
    if (p.renderer) mpv_render_context_free(p.renderer);
    if (p.mpv) mpv_terminate_destroy(p.mpv);
    if (fd >= 0) close(fd);
    if (p.window) yarix_window_close(p.window);
    close(p.wake[0]);
    close(p.wake[1]);
    free(p.pixels);
    return status;
}
