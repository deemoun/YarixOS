// Exercise libretro file launch by checking the pixels drawn by a DOS program.
#include <libretro.h>
#include <stdio.h>
#include <string.h>

static bool rendered;
static const char *save_dir;

static bool environment(unsigned command, void *value) {
    switch (command) {
    case RETRO_ENVIRONMENT_SET_PIXEL_FORMAT:
        return *(enum retro_pixel_format *)value == RETRO_PIXEL_FORMAT_XRGB8888;
    case RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY:
    case RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY:
        *(const char **)value = save_dir;
        return true;
    case RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE:
        *(bool *)value = false;
        return true;
    default:
        return false;
    }
}

static void video(const void *pixels, unsigned w, unsigned h, size_t pitch) {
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
static void poll_input(void) {}
static int16_t input(unsigned port, unsigned device, unsigned index, unsigned id) { return 0; }
static void sample(int16_t l, int16_t r) {}
static size_t audio(const int16_t *data, size_t frames) { return frames; }

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    save_dir = argv[2];
    struct retro_game_info game = {.path = argv[1]};
    retro_set_environment(environment);
    retro_set_video_refresh(video);
    retro_set_input_poll(poll_input);
    retro_set_input_state(input);
    retro_set_audio_sample(sample);
    retro_set_audio_sample_batch(audio);
    retro_init();
    if (!retro_load_game(&game)) return 1;
    for (unsigned frame = 0; frame < 1200 && !rendered; frame++) retro_run();
    retro_unload_game();
    retro_deinit();
    if (!rendered) fprintf(stderr, "Missing DOS video marker for %s\n", argv[1]);
    return rendered ? 0 : 1;
}
