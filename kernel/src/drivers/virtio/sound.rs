//! QEMU virtio-sound stream 0: stereo signed 16-bit LE, 48 kHz, synchronous playback.
use super::dma::DmaBuf;
use super::{
    Buf, Driver, Transport, VirtioError, Virtqueue, device_id, irq_ctx, leak, register_irq,
};
use crate::object::{Error, KResult};
use crate::sync::{Mutex, Once};
use core::sync::atomic::{AtomicU8, Ordering};

pub const DRIVER: Driver = Driver {
    device_id: device_id::SOUND,
    name: "virtio-sound",
    probe,
};
const PERIOD: usize = 3840; // 20 ms
const OK: u32 = 0x8000;
const SET_PARAMS: u32 = 0x101;
const PREPARE: u32 = 0x102;
const RELEASE: u32 = 0x103;
const START: u32 = 0x104;
const STOP: u32 = 0x105;

struct Sound {
    transport: Transport,
    control: Virtqueue,
    tx: Virtqueue,
    // Serializes whole clips and owns the control, status and sample buffers.
    buffer: Mutex<DmaBuf>,
}
static DEVICE: Once<&'static Sound> = Once::new();
static VOLUME: AtomicU8 = AtomicU8::new(65);

fn probe(mut transport: Transport) -> Result<(), VirtioError> {
    transport.negotiate(0)?;
    let control = transport.setup_queue(0, 8)?;
    let tx = transport.setup_queue(2, 8)?;
    let dev = leak(Sound {
        transport,
        control,
        tx,
        buffer: Mutex::new(DmaBuf::new(64 + PERIOD).ok_or(VirtioError::NoMemory)?),
    });
    register_irq(&dev.transport, interrupt, dev)?;
    dev.transport.driver_ok();
    let _ = DEVICE.set(dev);
    Ok(())
}

fn interrupt(_: u32, ctx: usize) {
    // SAFETY: probe registers the permanent Sound instance as the IRQ context.
    let dev = unsafe { irq_ctx::<Sound>(ctx) };
    dev.transport.ack_interrupt();
    dev.control.complete_irq();
    dev.tx.complete_irq();
}

pub fn volume() -> KResult<u8> {
    #[cfg(feature = "pi-zero-2w")]
    if crate::pi_zero_2w::bluetooth::audio_active() {
        return Ok(VOLUME.load(Ordering::Relaxed));
    }
    DEVICE.get().ok_or(Error::NOT_FOUND)?;
    Ok(VOLUME.load(Ordering::Relaxed))
}
pub fn set_volume(value: u8) {
    VOLUME.store(value, Ordering::Relaxed);
}

impl Sound {
    fn command(&self, b: &DmaBuf, op: u32) -> KResult<()> {
        b.write(0, op);
        b.write(4, 0u32); // stream ID
        let len = if op == SET_PARAMS {
            b.write(8, (4 * PERIOD) as u32);
            b.write(12, PERIOD as u32);
            b.write(16, 0u32); // no optional stream features
            b.write_bytes(20, &[2, 5, 7, 0]); // channels, S16, 48000, padding
            24
        } else {
            8
        };
        b.write(32, 0u32);
        let used = self
            .control
            .request(&[Buf::out(b.pa(0), len), Buf::inp(b.pa(32), 4)])
            .map_err(|_| Error::IO)?;
        if used < 4 || b.read::<u32>(32) != OK {
            return Err(Error::IO);
        }
        Ok(())
    }

    fn send(&self, b: &DmaBuf, pcm: &[u8]) -> KResult<()> {
        for chunk in pcm.chunks(PERIOD) {
            let gain = i32::from(VOLUME.load(Ordering::Relaxed));
            for (i, pair) in chunk.chunks_exact(2).enumerate() {
                let sample = i32::from(i16::from_le_bytes([pair[0], pair[1]]));
                b.write(64 + i * 2, (sample * gain / 100) as u16);
            }
            b.write(0, 0u32);
            b.write(32, 0u32);
            let used = self
                .tx
                .request(&[
                    Buf::out(b.pa(0), 4),
                    Buf::out(b.pa(64), chunk.len() as u32),
                    Buf::inp(b.pa(32), 8),
                ])
                .map_err(|_| Error::IO)?;
            if used < 8 || b.read::<u32>(32) != OK {
                return Err(Error::IO);
            }
        }
        Ok(())
    }
}

pub fn play(pcm: &[u8]) -> KResult<()> {
    #[cfg(feature = "pi-zero-2w")]
    if crate::pi_zero_2w::bluetooth::audio_active() {
        return crate::pi_zero_2w::bluetooth::play(pcm, VOLUME.load(Ordering::Relaxed))
            .map_err(|_| Error::IO);
    }
    let dev = DEVICE.get().ok_or(Error::NOT_FOUND)?;
    let b = dev.buffer.lock();
    dev.command(&b, SET_PARAMS)?;
    dev.command(&b, PREPARE)?;
    let result = dev.command(&b, START).and_then(|()| {
        let transfer = dev.send(&b, pcm);
        transfer.and(dev.command(&b, STOP))
    });
    result.and(dev.command(&b, RELEASE))
}
