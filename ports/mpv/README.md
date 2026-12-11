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
