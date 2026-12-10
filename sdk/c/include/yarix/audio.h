#pragma once
#include <stdint.h>
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
/* 48 kHz signed 16-bit interleaved stereo, using system output and volume. */
typedef struct yarix_audio_stream yarix_audio_stream;
yarix_audio_stream *yarix_audio_open(void); /* NULL if unavailable */
size_t yarix_audio_write(yarix_audio_stream *, const int16_t *, size_t frames);
void yarix_audio_close(yarix_audio_stream *); /* drains queued audio */
#ifdef __cplusplus
}
#endif
