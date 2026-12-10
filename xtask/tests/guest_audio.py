"""Read PCM captured from a QEMU guest audio device."""
import io
import struct
import wave


def open_capture(path):
    data = bytearray(path.read_bytes())
    # Some QEMU wav backends leave streaming RIFF sizes at zero on shutdown.
    if data.startswith(b"RIFF\0\0\0\0WAVE") and data[36:44] == b"data\0\0\0\0":
        struct.pack_into("<I", data, 4, len(data) - 8)
        struct.pack_into("<I", data, 40, len(data) - 44)
    return wave.open(io.BytesIO(data), "rb")
