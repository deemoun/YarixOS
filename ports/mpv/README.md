# YarixOS Player

Player embeds libmpv 0.39.0 in a native YarixOS raster window. Each guest image includes its architecture-matched executable at `/bin/player` and a sample at `/examples/media/flower.mp4`.

Files, Directory Navigator's desktop opener, and the shell use the same MP4 file-type check. The player opens the selected file read-only. Libmpv reads and seeks through native file callbacks and renders BGRX frames into the window. Its YarixOS audio output asks mpv to convert to 48 kHz signed 16-bit stereo, then submits 20 ms blocks to the guest audio device. Launch Player from Applications to choose a video or play the bundled sample. Its transport bar supports play/pause and click-to-seek. Space toggles pause and Left/Right seek five seconds.

The build enables local MOV/MP4 demuxing and software H.264 and AAC decoding. Performance depends on video resolution and the emulator. Other codecs require enabling and testing their decoders.

## Build and verify

The regular image build unpacks the player from `ports/mpv/packages`. To rebuild the executable from source, prepare the native Qt SDK for the target as described in `ports/qt/README.md`. The cross-build reuses that SDK's C/C++ runtime, musl headers and LLVM tools. Run these commands from the repository root, one architecture at a time.

```sh
ports/mpv/build.sh aarch64
ports/mpv/build.sh x86_64
cargo xtask build --release
sh build-x86.sh
python3 xtask/tests/mpv_guest.py aarch64 assets/examples/media/flower.mp4 /path/to/aarch64/dn
python3 xtask/tests/mpv_guest.py x86_64 assets/examples/media/flower.mp4 /path/to/x86_64/dn
```

The tests seed disposable data disks and operate Files and unmodified Linux DN using guest keyboard events. They check playback position before and after seeking, compare captured compositor frames, and look for the 523 Hz soundtrack in the emulated sound-device output.

Source locations and archive SHA-256 values are in `sources.lock`. The mpv patch registers the YarixOS audio output and omits terminal-only features. The libplacebo patch selects its portable floating-point conversion fallback. Third-party notices and the sample attribution ship under `/licenses/player`.

The fixture uses MDN's CC0 flower footage. To reproduce the low-resolution clip with an audible test tone from the original flower.mp4:

```sh
ffmpeg -stream_loop -1 -i flower.mp4 -f lavfi -i sine=frequency=523:sample_rate=48000 \
  -t 18 -map 0:v:0 -map 1:a:0 -vf scale=320:180 -r 15 -c:v libx264 -preset veryfast \
  -g 15 -pix_fmt yuv420p -c:a aac -ac 2 -movflags +faststart flower-tone.mp4
```

## YarixAmp

The same build produces a separate audio worker for the Rust YarixAmp bundle.
Run `ports/mpv/link-audio.sh aarch64` or `ports/mpv/link-audio.sh x86_64`
after a full build to relink only the worker. Each release image unpacks its
matching worker at /bin/audiocodec. This uses FFmpeg's local demuxers, audio
decoders and resampler directly. No host media tools are needed at runtime.

The helper opens one file per process. With argument `play` and a start time
in seconds it writes an eight-byte little-endian duration in microseconds
(zero if unknown), followed by interleaved stereo 48 kHz S16LE PCM. A numeric
bitrate argument selects an MP3 stream instead. YarixAmp drains the channel
on a worker with backpressure, applies the listening EQ only during playback,
and checks child exit before reporting a successful conversion.

The encoder under shine/ comes from [Shine 3.1.1](https://github.com/toots/shine/tree/3.1.1/src/lib).
It includes the generic multiplication backend and the library license.
The local l3mdct.h prototype matches its implementation for newer Clang.
The guest license is under /licenses/player/shine-3.1.1-COPYING.txt.

Run `python3 xtask/tests/yarixamp.py aarch64` or
`python3 xtask/tests/yarixamp.py x86_64` after building the corresponding
release image and the yarix-fs example. Host ffmpeg generates a test tone.
The test drives the guest's Open and Convert actions, checks the output size
and captures sound before and after conversion.

The worker's `info` mode returns source properties for audio and video.
The little-endian version 1 header contains five u32 values (version,
sample rate, channels, width, height), then a u64 duration in microseconds.
Five NUL-terminated UTF-8 strings follow (audio codec, video codec, title,
artist, album). The runtime bounds and validates the entire response.
Application code should use the [desktop media SDK](../../libs/sdk/README.md).

Playback sends 960 stereo frames per packet (20 ms, 3,840 bytes). Keep
packets within the x86 channel's 4 KiB writable guarantee. The MP3 encoder
continues to consume 1,152 frames per pass. Run
`python3 xtask/tests/yarixamp_mix.py aarch64` and the x86_64 variant
to check two overlapping tones, discontinuities, and independent pause.
