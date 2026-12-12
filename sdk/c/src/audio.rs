use alloc::boxed::Box;
use yarixos_rt::audio::Playback;

#[unsafe(no_mangle)]
pub extern "C" fn yarix_audio_open() -> *mut Playback {
    Playback::open().map_or(core::ptr::null_mut(), |s| Box::into_raw(Box::new(s)))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn yarix_audio_write(
    stream: *const Playback,
    data: *const i16,
    frames: usize,
) -> usize {
    if stream.is_null() || data.is_null() || frames > isize::MAX as usize / 4 {
        return 0;
    }
    // SAFETY: the caller owns an open stream and supplies two samples per frame.
    unsafe { (&*stream).write(core::slice::from_raw_parts(data, frames * 2)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn yarix_audio_close(stream: *mut Playback) {
    if !stream.is_null() {
        // SAFETY: the caller relinquishes the unique pointer from yarix_audio_open.
        drop(unsafe { Box::from_raw(stream) });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn yarix_audio_available() -> i32 {
    i32::from(yarixos_rt::sys::audio_volume().is_ok())
}

/// Submit interleaved stereo PCM synchronously. The caller can use completion
/// as its playback clock without counting samples dropped by a best-effort queue.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn yarix_audio_play_block(data: *const i16, frames: usize) -> i32 {
    if data.is_null() || !(1..=48000).contains(&frames) {
        return -1;
    }
    // SAFETY: the caller supplies two initialized samples for every frame.
    let samples = unsafe { core::slice::from_raw_parts(data, frames * 2) };
    yarixos_rt::sys::audio_play(samples).map_or(-1, |_| 0)
}
