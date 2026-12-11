#pragma once
#include <stdint.h>
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
/* 48 kHz signed 16-bit interleaved stereo, using system output and volume. */
int yarix_audio_available(void);
/* Blocks until device completion. 1..48000 stereo frames, 0 on success. */
int yarix_audio_play_block(const int16_t *samples, size_t frames);
typedef struct yarix_audio_stream yarix_audio_stream;
yarix_audio_stream *yarix_audio_open(void); /* NULL if unavailable */
size_t yarix_audio_write(yarix_audio_stream *, const int16_t *, size_t frames);
void yarix_audio_close(yarix_audio_stream *); /* drains queued audio */
#ifdef __cplusplus
}
#endif
