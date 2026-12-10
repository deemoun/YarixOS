#include <yarix/window.h>
#include <stdlib.h>
#include <stdio.h>

int main(void) {
    YarixWindow *window = yarix_window_open("Raster test", 240, 160);
    if (!window) return 1;
    YarixEvent event;
    int committed = 0, result = 1;
    while (yarix_window_event(window, &event, 1) == 1) {
        if (event.kind == YARIX_RESIZE) {
            size_t count = (size_t)event.x * event.y;
            uint32_t *pixels = malloc(count * sizeof(*pixels));
            if (!pixels) break;
            for (size_t i = 0; i < count; ++i)
                pixels[i] = i < count / 2 ? 0xff23687b : 0xff993b30;
            committed = yarix_window_present(window, pixels, event.x, event.y, event.x);
            free(pixels);
            if (committed != 1) break;
        }
        if (event.kind == YARIX_FRAME && committed) {
            printf("raster frame acknowledged\n");
            result = 0;
            break;
        }
        if (event.kind == YARIX_CLOSE) break;
    }
    yarix_window_close(window);
    return result;
}
