use alloc::boxed::Box;
use vibe_rt::audio::Playback;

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
