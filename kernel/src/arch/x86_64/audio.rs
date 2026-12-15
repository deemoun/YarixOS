//! Common x86 playback ownership, software gain and pinned PCM buffers.
use super::{ac97, hda, memory};
use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering, fence};
use yarixos_abi::err;
const CHUNK: usize = 8192;
const LIMIT: usize = 48000 * 4;
struct Device {
    descriptors: usize,
    buffers: [usize; LIMIT.div_ceil(CHUNK)],
}
static DEVICE: crate::once::Once<Device> = crate::once::Once::new();
static OWNER: AtomicUsize = AtomicUsize::new(0);
static STATUS: AtomicU8 = AtomicU8::new(0);
static VOLUME: AtomicU8 = AtomicU8::new(65);

pub fn init() {
    if hda::init().is_none() {
        ac97::init();
    }
    if hda::ready() || ac97::ready() || super::xhci::audio_ready() {
        ensure_buffers();
    }
}
// Also reached from deferred USB hotplug, never the completion IRQ.
pub(super) fn ensure_buffers() {
    DEVICE.call_once(|| Device {
            descriptors: memory::pages(0),
            buffers: core::array::from_fn(|_| memory::pages(1)),
    });
}
pub fn complete(status: u8) {
    STATUS.store(status, Ordering::Release)
}
pub fn volume() -> Result<u8, i64> {
    if !hda::ready() && !ac97::ready() && !super::xhci::audio_ready(){return Err(err::NOT_FOUND)}
    DEVICE.get().ok_or(err::NOT_FOUND)?;
    Ok(VOLUME.load(Ordering::Relaxed))
}
pub fn set_volume(value: u8) -> Result<(), i64> {
    volume()?;
    VOLUME.store(value, Ordering::Relaxed);
    Ok(())
}
pub fn start(tid: usize, pcm: &[u8]) -> Result<(), i64> {
    let d = DEVICE.get().ok_or(err::NOT_FOUND)?;
    if pcm.is_empty() || pcm.len() > LIMIT || pcm.len() % 4 != 0 {
        return Err(err::INVALID);
    }
    if OWNER.load(Ordering::Relaxed) != 0 {
        return Err(err::BUSY);
    }

    let hd = hda::ready();
    let usb = !hd && !ac97::ready();
    if usb && !super::xhci::audio_ready() {
        return Err(err::NOT_FOUND);
    }
    if !hd && !usb {
        ac97::prepare()?;
    }
    let bytes = if hd {
        pcm.len().next_multiple_of(128).max(256)
    } else {
        pcm.len()
    };
    let count = bytes.div_ceil(CHUNK);
    let entries = if hd { count.max(2) } else { count };
    let gain = i32::from(VOLUME.load(Ordering::Relaxed));
    for i in 0..count {
        let start = i * CHUNK;
        let len = (bytes - start).min(CHUNK);
        let chunk = &pcm[start..(start + len).min(pcm.len())];
        // SAFETY: idle pinned DMA pages. Each descriptor covers at most one
        // 8 KiB allocation, and the list occupies at most 24 x 16 bytes.
        unsafe {
            let dst = core::slice::from_raw_parts_mut(d.buffers[i] as *mut i16, len / 2);
            dst.fill(0);
            for (sample, pair) in dst.iter_mut().zip(chunk.chunks_exact(2)) {
                *sample = (i32::from(i16::from_le_bytes([pair[0], pair[1]])) * gain / 100) as i16;
            }
            if hd {
                let entry = |j: usize, base: usize, n: usize| {
                    let p = (d.descriptors as *mut u32).add(j * 4);
                    p.write_volatile(base as u32);
                    p.add(1).write_volatile((base >> 32) as u32);
                    p.add(2).write_volatile(n as u32);
                    p.add(3).write_volatile(u32::from(j + 1 == entries));
                };
                if count == 1 {
                    entry(0, d.buffers[i], 128);
                    entry(1, d.buffers[i] + 128, len - 128)
                } else {
                    entry(i, d.buffers[i], len)
                }
            } else {
                let p = (d.descriptors as *mut u32).add(i * 2);
                p.write_volatile(d.buffers[i] as u32);
                p.add(1).write_volatile((len / 2) as u32);
            }
        }
    }
    fence(Ordering::SeqCst);
    STATUS.store(0, Ordering::Relaxed);
    OWNER.store(tid, Ordering::Relaxed);
    if usb {
        super::xhci::play(bytes)
    } else if hd {
        hda::play(d.descriptors, bytes, entries)
    } else {
        ac97::play(d.descriptors, entries)
    }
    Ok(())
}
pub fn owns(tid: usize) -> bool {
    OWNER.load(Ordering::Relaxed) == tid
}
pub fn done(tid: usize) -> bool {
    owns(tid) && STATUS.load(Ordering::Acquire) != 0
}
pub fn finish(tid: usize) -> Result<(), i64> {
    if !owns(tid) {
        return Ok(());
    }
    if hda::ready() {
        hda::stop()
    } else if ac97::ready() {
        ac97::stop()
    } else {
        super::xhci::cancel_audio()
    }
    let status = STATUS.swap(0, Ordering::Relaxed);
    OWNER.store(0, Ordering::Relaxed);
    if status & 16 != 0 {
        Err(err::IO)
    } else if status & 4 == 0 {
        Err(err::TIMED_OUT)
    } else {
        Ok(())
    }
}

pub(super) fn packet(dst: usize, offset: usize, n: usize) {
    let d = DEVICE.get().unwrap();
    let first = n.min(CHUNK - offset % CHUNK);
    // SAFETY: driver owns a free 256-byte DMA slot. The bounded playback
    // offset addresses at most two pinned source chunks, immutable during DMA.
    unsafe {
        core::ptr::write_bytes(dst as *mut u8, 0, 192);
        core::ptr::copy_nonoverlapping(
            (d.buffers[offset / CHUNK] + offset % CHUNK) as *const u8,
            dst as *mut u8,
            first,
        );
        if first < n {
            core::ptr::copy_nonoverlapping(
                d.buffers[offset / CHUNK + 1] as *const u8,
                (dst + first) as *mut u8,
                n - first,
            );
        }
    }
}
