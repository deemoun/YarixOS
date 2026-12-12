// One file per worker process. stdout is a binary stream, never a log.
#include <libavformat/avformat.h>
#include <libavcodec/avcodec.h>
#include <libswresample/swresample.h>
#include <unistd.h>
#include <fcntl.h>
#include "shine/layer3.h"

static SwrContext *resampler;
static shine_t encoder;
static int16_t pcm[1152 * 2];
static int used, produced;

static int emit(const void *data, int bytes) {
    const uint8_t *p = data;
    while (bytes > 0) {
        // x86 channel WRITABLE guarantees a 4 KiB stream write. Larger
        // messages can fail with LIMIT when the reader is playing audio.
        int n = write(1, p, bytes > 4096 ? 4096 : bytes);
        if (n <= 0) return -1;
        bytes -= n;
        p += n;
    }
    return 0;
}

// ID3v2.4 uses four 7-bit bytes for both the tag and frame sizes.
static void syncsafe(uint8_t *dst, unsigned size) {
    for (int i = 3; i >= 0; --i, size >>= 7) dst[i] = size & 127;
}

struct TagFrame {
    const char *id;
    const char *prefix;
    int prefix_size;
    const void *data;
    int size;
};

// Plan frames using demuxer-owned bytes so stdout never needs seeking and
// embedded pictures do not require a second full-size allocation.
static int write_tags(const AVFormatContext *fmt, const AVStream *audio) {
    static const struct { const char *key, *id; } fields[] = {
        {"title","TIT2"}, {"artist","TPE1"}, {"album","TALB"},
        {"album_artist","TPE2"}, {"composer","TCOM"}, {"genre","TCON"},
        {"date","TDRC"}, {"track","TRCK"}, {"disc","TPOS"},
        {"copyright","TCOP"}, {"publisher","TPUB"}, {"comment","COMM"},
        {"lyrics","USLT"},
    };
    struct TagFrame frames[FF_ARRAY_ELEMS(fields) + 1];
    unsigned count = 0, total = 0;
    for (unsigned i = 0; i < FF_ARRAY_ELEMS(fields); ++i) {
        const AVDictionaryEntry *tag = av_dict_get(audio->metadata, fields[i].key, NULL, 0);
        if (!tag) tag = av_dict_get(fmt->metadata, fields[i].key, NULL, 0);
        if (!tag || !tag->value[0]) continue;
        size_t len = strlen(tag->value);
        if (len > 1024 * 1024) continue;
        // UTF-8, with undetermined language and empty descriptor for COMM/USLT.
        int prefix = fields[i].id[0] == 'T' ? 1 : 5;
        frames[count++] = (struct TagFrame){fields[i].id, "\003und\0", prefix, tag->value, (int)len};
        total += 10 + prefix + len;
    }
    for (unsigned i = 0; i < fmt->nb_streams; ++i) {
        const AVStream *s = fmt->streams[i];
        const AVPacket *pic = &s->attached_pic;
        if (!(s->disposition & AV_DISPOSITION_ATTACHED_PIC) || !pic->data ||
            pic->size <= 0 || pic->size > 16 * 1024 * 1024) continue;
        // APIC: encoding, terminated MIME type, front cover, empty description.
        static const char jpg[] = "\0image/jpeg\0\003";
        static const char png[] = "\0image/png\0\003";
        int jpeg = s->codecpar->codec_id == AV_CODEC_ID_MJPEG;
        if (!jpeg && s->codecpar->codec_id != AV_CODEC_ID_PNG) continue;
        int prefix = jpeg ? sizeof(jpg) : sizeof(png);
        frames[count++] = (struct TagFrame){"APIC", jpeg ? jpg : png, prefix, pic->data, pic->size};
        total += 10 + prefix + pic->size;
        break;
    }
    if (!count) return 0;
    uint8_t header[10] = {'I','D','3',4};
    syncsafe(header + 6, total);
    if (emit(header, 10)) return -1;
    for (unsigned i = 0; i < count; ++i) {
        const struct TagFrame *f = &frames[i];
        uint8_t frame[10] = {0};
        memcpy(frame, f->id, 4);
        syncsafe(frame + 4, f->size + f->prefix_size);
        if (emit(frame, 10) || emit(f->prefix, f->prefix_size) || emit(f->data, f->size))
            return -1;
    }
    return 0;
}

static int output(void) {
    int bytes = used * 4;
    unsigned char *data = (unsigned char *)pcm;
    if (encoder) {
        memset(pcm + used * 2, 0, (1152 - used) * 4);
        data = shine_encode_buffer_interleaved(encoder, pcm, &bytes);
    }
    used = 0;
    produced = 1;
    return emit(data, bytes);
}

static int convert(AVFrame *frame) {
    if (!resampler) {
        if (!frame) return -1;
        AVChannelLayout stereo = AV_CHANNEL_LAYOUT_STEREO;
        if (swr_alloc_set_opts2(&resampler, &stereo, AV_SAMPLE_FMT_S16, 48000,
                &frame->ch_layout, frame->format, frame->sample_rate, 0, NULL) < 0 ||
            swr_init(resampler) < 0) return -1;
    }
    const uint8_t **in = frame ? (const uint8_t **)frame->extended_data : NULL;
    int count = frame ? frame->nb_samples : 0;
    // 20 ms per playback packet, aligned with the desktop mixer and VirtIO.
    const int block = encoder ? 1152 : 960;
    for (;;) {
        uint8_t *dst = (uint8_t *)(pcm + used * 2);
        int n = swr_convert(resampler, &dst, block - used, in, count);
        if (n < 0) return -1;
        used += n;
        if (used < block) return 0;
        if (output()) return -1;
        count = 0;
        // A non-null empty input drains buffered frames without flushing the filter.
    }
}

static int read_input(void *opaque, uint8_t *buf, int size) {
    int n = read(*(int *)opaque, buf, size);
    return n > 0 ? n : n ? AVERROR(EIO) : AVERROR_EOF;
}

static int64_t seek_input(void *opaque, int64_t offset, int whence) {
    int fd = *(int *)opaque;
    if (whence == AVSEEK_SIZE) {
        int64_t pos = lseek(fd, 0, SEEK_CUR);
        int64_t end = lseek(fd, 0, SEEK_END);
        lseek(fd, pos, SEEK_SET);
        return end;
    }
    return lseek(fd, offset, whence);
}

// Versioned little-endian header followed by five bounded NUL-terminated strings.
// Both guest architectures are little endian. No compressed packet data is sent.
static int describe(AVFormatContext *fmt) {
    int audio = av_find_best_stream(fmt, AVMEDIA_TYPE_AUDIO, -1, -1, NULL, 0);
    int video = av_find_best_stream(fmt, AVMEDIA_TYPE_VIDEO, -1, -1, NULL, 0);
    if (video >= 0 && (fmt->streams[video]->disposition & AV_DISPOSITION_ATTACHED_PIC))
        video = -1;
    const AVCodecParameters *a = audio < 0 ? NULL : fmt->streams[audio]->codecpar;
    const AVCodecParameters *v = video < 0 ? NULL : fmt->streams[video]->codecpar;
    uint32_t info[] = {1, a ? a->sample_rate : 0, a ? a->ch_layout.nb_channels : 0,
                       v ? v->width : 0, v ? v->height : 0};
    int64_t duration = fmt->duration > 0 ? fmt->duration : 0;
    const char *names[] = {"title", "artist", "album"};
    const char *values[] = {a ? avcodec_get_name(a->codec_id) : "",
                            v ? avcodec_get_name(v->codec_id) : "", "", "", ""};
    for (int i = 0; i < 3; i++) {
        const AVDictionaryEntry *tag = a ? av_dict_get(fmt->streams[audio]->metadata, names[i], NULL, 0) : NULL;
        if (!tag) tag = av_dict_get(fmt->metadata, names[i], NULL, 0);
        if (tag && strlen(tag->value) <= 4096) values[i + 2] = tag->value;
    }
    if (emit(info, sizeof(info)) || emit(&duration, sizeof(duration))) return 15;
    for (unsigned i = 0; i < FF_ARRAY_ELEMS(values); i++)
        if (emit(values[i], strlen(values[i]) + 1)) return 15;
    return 0;
}

int main(int argc, char **argv) {
    av_log_set_level(AV_LOG_QUIET);
    if (argc < 2) return 1;
    int fd = open(argv[1], O_RDONLY);
    if (fd < 0) return 2;
    AVFormatContext *fmt = avformat_alloc_context();
    uint8_t *buffer = av_malloc(32768);
    if (!fmt || !buffer) return 3;
    fmt->pb = avio_alloc_context(buffer, 32768, 0, &fd, read_input, NULL, seek_input);
    if (!fmt->pb || avformat_open_input(&fmt, NULL, NULL, NULL) < 0 ||
        avformat_find_stream_info(fmt, NULL) < 0) return 4;
    if (argc == 3 && !strcmp(argv[2], "info")) return describe(fmt);
    const AVCodec *codec;
    int index = av_find_best_stream(fmt, AVMEDIA_TYPE_AUDIO, -1, -1, &codec, 0);
    if (index < 0) return 5;
    AVCodecContext *ctx = avcodec_alloc_context3(codec);
    AVFrame *frame = av_frame_alloc();
    AVPacket *packet = av_packet_alloc();
    if (!ctx || !frame || !packet ||
        avcodec_parameters_to_context(ctx, fmt->streams[index]->codecpar) < 0 ||
        avcodec_open2(ctx, codec, NULL) < 0) return 6;
    if (argc > 2 && !strcmp(argv[2], "play")) {
        int64_t duration = fmt->duration > 0 ? fmt->duration : 0;
        int64_t start = argc > 3 ? atoi(argv[3]) : 0;
        if (start > 0 && av_seek_frame(fmt, -1, start * AV_TIME_BASE, AVSEEK_FLAG_BACKWARD) < 0)
            return 14;
        if (emit(&duration, sizeof(duration))) return 15;
    } else if (argc > 2) {
        shine_config_t config = { .wave = { PCM_STEREO, 48000 } };
        shine_set_config_mpeg_defaults(&config.mpeg);
        config.mpeg.mode = STEREO;
        config.mpeg.bitr = atoi(argv[2]);
        encoder = shine_initialise(&config);
        if (!encoder || shine_samples_per_pass(encoder) != 1152) return 7;
        if (write_tags(fmt, fmt->streams[index])) return 13;
    }
    for (;;) {
        int status = av_read_frame(fmt, packet);
        if (status < 0 && status != AVERROR_EOF) return 8;
        if (status < 0 || packet->stream_index == index) {
            if (avcodec_send_packet(ctx, status < 0 ? NULL : packet) < 0) return 9;
            int result;
            while ((result = avcodec_receive_frame(ctx, frame)) == 0) {
                if (frame->format != ctx->sample_fmt || frame->sample_rate != ctx->sample_rate ||
                    frame->ch_layout.nb_channels != ctx->ch_layout.nb_channels ||
                    convert(frame)) return 10;
            }
            if (result != AVERROR(EAGAIN) && result != AVERROR_EOF) return 11;
        }
        av_packet_unref(packet);
        if (status < 0) break;
    }
    if (convert(NULL) || (used && output()) || !produced) return 12;
    if (encoder) {
        int bytes;
        unsigned char *tail = shine_flush(encoder, &bytes);
        if (emit(tail, bytes)) return 13;
        shine_close(encoder);
    }
    // Process exit releases the input descriptor and all decoder allocations.
    return 0;
}
