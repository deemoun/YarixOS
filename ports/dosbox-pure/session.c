// YarixOS frontend for the DOSBox Pure libretro core.
#include "libretro.h"
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <yarix/audio.h>
#include <sys/stat.h>
extern void *memcpy(void *,const void *,size_t);

struct Input { unsigned kind; int code, value; };
extern int yarix_dos_open(void);
extern bool yarix_dos_closed(void);
extern bool yarix_dos_input(struct Input *);
extern void yarix_dos_frame(const uint32_t *, unsigned, unsigned, size_t);
struct guest_time { long sec, nsec; };
extern int nanosleep(const struct guest_time *, struct guest_time *);
extern int clock_gettime(int, struct guest_time *);
static long long now(void) {
    struct guest_time t = {0};
    clock_gettime(1, &t);
    return t.sec * 1000000000LL + t.nsec;
}
static bool rendered, testing, shutdown_requested;
static retro_keyboard_event_t keyboard;
static bool keys[RETROK_LAST];
static int mouse[7];
static const char *save_dir;

static bool environment(unsigned command, void *value) {
    switch (command) {
    case RETRO_ENVIRONMENT_SHUTDOWN:
        shutdown_requested = true;
        return true;
    case RETRO_ENVIRONMENT_SET_KEYBOARD_CALLBACK:
        keyboard = ((struct retro_keyboard_callback *)value)->callback;
        return true;
    case RETRO_ENVIRONMENT_SET_PIXEL_FORMAT:
        return *(enum retro_pixel_format *)value == RETRO_PIXEL_FORMAT_XRGB8888;
    case RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY:
    case RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY:
        *(const char **)value = save_dir;
        return true;
    case RETRO_ENVIRONMENT_GET_VARIABLE: {
        struct retro_variable *option = value;
        if (strcmp(option->key, "dosbox_pure_midi")) return false;
        option->value = "adlib";
        return true;
    }
    case RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE:
        *(bool *)value = false;
        return true;
    default:
        return false;
    }
}

static void video(const void *pixels, unsigned w, unsigned h, size_t pitch) {
    if (!testing) { yarix_dos_frame(pixels, w, h, pitch); return; }
    if (!pixels || w < 320 || h < 200) return;
    // The fixture fills VGA mode 13h with palette index 4 (dark red).
    const unsigned char *bytes = pixels;
    const unsigned points[][2] = {{1,1}, {w / 2,h / 2}, {w - 2,h - 2}};
    for (unsigned i = 0; i < 3; i++) {
        uint32_t pixel;
        memcpy(&pixel, bytes + points[i][1] * pitch + points[i][0] * 4, 4);
        if ((pixel & 0xffff) || ((pixel >> 16) & 255) < 128) return;
    }
    rendered = true;
}
static void poll_input(void) {
    struct Input event;
    mouse[0] = mouse[1] = 0;
    while (!testing && yarix_dos_input(&event)) {
        if (event.kind == 0 && (unsigned)event.code < RETROK_LAST) {
            keys[event.code] = event.value;
            if (keyboard) keyboard(event.value, event.code, 0, 0);
        } else if (event.kind == 1) {
            mouse[0] += event.code;
            mouse[1] += event.value;
        } else if (event.kind == 2 && (unsigned)event.code < 7) {
            mouse[event.code] = event.value;
        } else if (event.kind == 3) {
            for (unsigned i = 0; i < RETROK_LAST; ++i) {
                if (keys[i] && keyboard) keyboard(false, i, 0, 0);
                keys[i] = false;
            }
            for (unsigned i = 0; i < 7; ++i) mouse[i] = 0;
        }
    }
}
static int16_t input(unsigned port, unsigned device, unsigned index, unsigned id) {
    if (port) return 0;
    if (device == RETRO_DEVICE_MOUSE && id < 7) return mouse[id];
    if (device == RETRO_DEVICE_KEYBOARD && id < RETROK_LAST) return keys[id];
    return 0;
}
static yarix_audio_stream *output;
static unsigned source_rate, phase;

static size_t audio(const int16_t *data, size_t frames) {
    if (!output || !data) return frames;
    if (source_rate == 48000) {
        yarix_audio_write(output, data, frames);
    } else {
        // Keep fractional source time across callbacks for other mixer rates.
        int16_t buffer[512];
        size_t used = 0;
        for (size_t i = 0; i < frames; ++i) {
            phase += 48000;
            while (phase >= source_rate) {
                phase -= source_rate;
                buffer[used++] = data[2*i];
                buffer[used++] = data[2*i+1];
                if (used == 512) {
                    yarix_audio_write(output, buffer, used / 2);
                    used = 0;
                }
            }
        }
        if (used) yarix_audio_write(output, buffer, used / 2);
    }
    return frames;
}
static void sample(int16_t l, int16_t r) {
    const int16_t pair[2] = {l, r};
    audio(pair, 1);
}

int main(int argc, char **argv) {
    testing = argc == 3 && !strcmp(argv[1], "--self-test");
    if (argc > 2 && !testing) { fprintf(stderr, "usage: dosbox [DOS file]\n"); return 2; }
    const char *path = testing ? argv[2] : argc == 2 ? argv[1] : "/examples/dos/SHELL.BAT";
    char absolute[1024], cwd[768];
    if (*path != '/') {
        if (!getcwd(cwd, sizeof(cwd)) || snprintf(absolute, sizeof(absolute), "%s/%s", cwd, path) >= sizeof(absolute)) return 2;
        path = absolute;
    }
    save_dir = "/data/DOSBox";
    mkdir(save_dir, 0755);
    mkdir("/data/DosSoftware", 0755);
    if (!testing && yarix_dos_open() != 0) { fprintf(stderr, "DOSBox requires the YarixOS desktop\n"); return 1; }
    struct retro_game_info game = {.path = path};
    retro_set_environment(environment);
    retro_set_video_refresh(video);
    retro_set_input_poll(poll_input);
    retro_set_input_state(input);
    retro_set_audio_sample(sample);
    retro_set_audio_sample_batch(audio);
    retro_init();
    if (!retro_load_game(&game)) return 1;
    struct retro_system_av_info av = {0};
    retro_get_system_av_info(&av);
    if (!testing && av.timing.sample_rate >= 8000 && av.timing.sample_rate <= 192000) {
        source_rate = (unsigned)(av.timing.sample_rate + 0.5);
        output = yarix_audio_open();
    }
    long long interval = 1000000000LL / (av.timing.fps >= 10 && av.timing.fps <= 240 ? av.timing.fps : 60);
    long long deadline = now();
    for (unsigned frame = 0; !shutdown_requested; ++frame) {
        if (testing ? rendered || frame >= 1200 : yarix_dos_closed()) break;
        retro_run();
        if (!testing) {
            deadline += interval;
            long long remaining = deadline - now();
            if (remaining > 0) {
                struct guest_time delay = {0, remaining};
                nanosleep(&delay, NULL);
            } else deadline = now();
        }
    }
    retro_unload_game();
    retro_deinit();
    yarix_audio_close(output);
    if (testing && !rendered) fprintf(stderr, "Missing DOS video marker for %s\n", argv[1]);
    return !testing || rendered ? 0 : 1;
}
