// libmpv pull-mode audio output. The device completion clocks the next callback.
#include "audio/out/internal.h"
#include "audio/format.h"
#include "osdep/timer.h"
#include <pthread.h>
#include <yarix/audio.h>

enum { FRAMES = 960, RATE = 48000 };

struct priv {
    pthread_mutex_t mutex;
    pthread_cond_t changed;
    pthread_t thread;
    bool playing, stopping, in_flight;
};

static void *worker(void *data)
{
    struct ao *ao = data;
    struct priv *p = ao->priv;
    int16_t samples[FRAMES * 2];
    void *planes[] = {samples};
    pthread_mutex_lock(&p->mutex);
    while (!p->stopping) {
        while (!p->stopping && !p->playing)
            pthread_cond_wait(&p->changed, &p->mutex);
        if (p->stopping) break;
        p->in_flight = true;
        pthread_mutex_unlock(&p->mutex);
        ao_read_data(ao, planes, FRAMES, mp_time_ns() + 20000000, NULL, true, false);
        int failed = yarix_audio_play_block(samples, FRAMES);
        if (failed) ao_request_reload(ao);
        pthread_mutex_lock(&p->mutex);
        if (failed) p->playing = false;
        p->in_flight = false;
        pthread_cond_broadcast(&p->changed);
    }
    pthread_mutex_unlock(&p->mutex);
    return NULL;
}

static int init(struct ao *ao)
{
    struct priv *p = ao->priv;
    if (!yarix_audio_available()) return -1;
    ao->samplerate = RATE;
    ao->format = AF_FORMAT_S16;
    mp_chmap_from_channels(&ao->channels, 2);
    ao->device_buffer = FRAMES;
    if (pthread_mutex_init(&p->mutex, NULL)) return -1;
    if (!pthread_cond_init(&p->changed, NULL)) {
        if (!pthread_create(&p->thread, NULL, worker, ao)) return 0;
        pthread_cond_destroy(&p->changed);
    }
    pthread_mutex_destroy(&p->mutex);
    return -1;
}

static void start(struct ao *ao)
{
    struct priv *p = ao->priv;
    pthread_mutex_lock(&p->mutex);
    p->playing = true;
    pthread_cond_signal(&p->changed);
    pthread_mutex_unlock(&p->mutex);
}

static void reset(struct ao *ao)
{
    struct priv *p = ao->priv;
    pthread_mutex_lock(&p->mutex);
    p->playing = false;
    while (p->in_flight) pthread_cond_wait(&p->changed, &p->mutex);
    pthread_mutex_unlock(&p->mutex);
}

static void uninit(struct ao *ao)
{
    struct priv *p = ao->priv;
    pthread_mutex_lock(&p->mutex);
    p->stopping = true;
    pthread_cond_signal(&p->changed);
    pthread_mutex_unlock(&p->mutex);
    pthread_join(p->thread, NULL);
    pthread_cond_destroy(&p->changed);
    pthread_mutex_destroy(&p->mutex);
}

const struct ao_driver audio_out_yarix = {
    .description = "YarixOS audio", .name = "yarix",
    .init = init, .uninit = uninit, .start = start, .reset = reset,
    .priv_size = sizeof(struct priv),
};
