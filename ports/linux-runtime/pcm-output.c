// ALSA external PCM ioplug ABI (LP64). Keep libasound optional for non-audio
// programs. ALSA owns negotiation and state, Yarix owns the output clock.
extern void *calloc(unsigned long, unsigned long);
extern void free(void *);
extern int eventfd(unsigned, int);
extern int close(int);

struct area { const char *addr; unsigned first, step; };
struct output;
struct callbacks {
    int (*start)(struct output *);
    int (*stop)(struct output *);
    long (*pointer)(struct output *);
    long (*transfer)(struct output *, const struct area *, unsigned long, unsigned long);
    int (*release)(struct output *);
    int (*hw_params)(struct output *, void *);
    int (*hw_free)(struct output *);
    int (*sw_params)(struct output *, void *);
    int (*prepare)(struct output *);
    void (*unused[16])(void);
};
struct output {
    unsigned version;
    const char *name;
    unsigned flags;
    int poll_fd;
    unsigned poll_events, mmap_rw;
    const struct callbacks *callback;
    void *private_data, *pcm;
    int stream, state;
    unsigned long appl_ptr, hw_ptr;
    int nonblock, access, format;
    unsigned channels, rate;
    unsigned long period_size, buffer_size;
    unsigned long position;
};

static int pcm_ok(struct output *io) { (void)io; return 0; }
static int pcm_reset(struct output *io) { io->position = 0; return 0; }
static long pcm_position(struct output *io) { return io->position; }
static int pcm_release(struct output *io) {
    close(io->poll_fd);
    free(io);
    return 0;
}
static long pcm_transfer(struct output *io, const struct area *areas,
                         unsigned long offset, unsigned long frames) {
    if (!frames) return 0;
    if (!io->buffer_size || areas[0].step != 32 || areas[0].first) return -22;
    if (frames > io->period_size) frames = io->period_size;
    if (syscall(0x59580005, areas[0].addr + offset * 4, frames * 4) < 0)
        return -*__errno_location();
    io->position = (io->position + frames) % io->buffer_size;
    return frames;
}
static const struct callbacks pcm_callbacks = {
    .start = pcm_ok, .stop = pcm_ok, .pointer = pcm_position,
    .transfer = pcm_transfer, .release = pcm_release, .prepare = pcm_reset
};

int snd_pcm_open(void **pcm, const char *name, int stream, int mode) {
    void *next = (void *)-1L;
    if (stream || strcmp(name, "default")) {
        int (*open_pcm)(void **, const char *, int, int) = dlsym(next, "snd_pcm_open");
        return open_pcm ? open_pcm(pcm, name, stream, mode) : -19;
    }
    if (syscall(0x59580006) < 0) return -19;
    int (*create)(struct output *, const char *, int, int) = dlsym(next, "snd_pcm_ioplug_create");
    int (*limit)(struct output *, int, unsigned, const unsigned *) =
        dlsym(next, "snd_pcm_ioplug_set_param_list");
    int (*destroy)(struct output *) = dlsym(next, "snd_pcm_ioplug_delete");
    if (!create || !limit || !destroy) return -38;
    struct output *io = calloc(1, sizeof(*io));
    if (!io) return -12;
    io->version = 0x010002;
    io->name = "YarixOS PCM";
    io->callback = &pcm_callbacks;
    // Writes block on native audio completion. Between submissions the device
    // is writable, including when the application waits on its stop pipe.
    io->poll_fd = eventfd(0, 0x80800);
    if (io->poll_fd < 0) { free(io); return -24; }
    io->poll_events = 4;
    int rc = create(io, name, stream, mode);
    if (rc < 0) { pcm_release(io); return rc; }
    // RW_INTERLEAVED, S16_LE, stereo, 48 kHz, period bytes, buffer bytes, periods.
    static const unsigned params[] = {3, 2, 2, 48000, 3840, 7680, 2};
    for (unsigned i = 0; i < sizeof(params)/sizeof(*params); ++i) {
        rc = limit(io, i, 1, &params[i]);
        if (rc < 0) { destroy(io); return rc; }
    }
    *pcm = io->pcm;
    return 0;
}
