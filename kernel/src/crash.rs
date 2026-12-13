//! Register-only ELF64 core. A fault may interrupt a reader. Never wait or
//! allocate at the fault site, and never expose another account's registers.
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
static BUSY: AtomicBool = AtomicBool::new(false);
static OWNER: AtomicU64 = AtomicU64::new(u64::MAX);
static WORDS: [AtomicU64; 36] = [const { AtomicU64::new(0) }; 36];
// A bounded frame-pointer walk, separate from the debugger-compatible core.
static TRACE: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];
pub fn capture(
    uid: u32,
    pid: u64,
    signal: u64,
    regs: &[u64],
    mut read: impl FnMut(usize, &mut [u8]) -> bool,
) {
    let (mut fp, sp, pc) = if cfg!(target_arch = "aarch64") {
        (regs[29], regs[31], regs[32])
    } else {
        (regs[4], regs[19], regs[16])
    };
    let mut trace = [0u64; 12];
    trace[0] = pc;
    let mut low = sp;
    for addr in &mut trace[1..] {
        if fp == 0 || fp < low || fp - sp > 8 * 1024 * 1024 || fp % 16 != 0 {
            break;
        }
        let mut buf = [0; 16];
        if !read(fp as usize, &mut buf) {
            break;
        }
        *addr = u64::from_le_bytes(buf[8..].try_into().unwrap());
        if *addr == 0 {
            break;
        }
        low = fp.saturating_add(16);
        fp = u64::from_le_bytes(buf[..8].try_into().unwrap());
    }
    if BUSY.swap(true, Ordering::Acquire) {
        return;
    }
    for (dst, addr) in TRACE.iter().zip(trace) {
        dst.store(addr, Ordering::Relaxed);
    }
    OWNER.store(uid as u64, Ordering::Relaxed);
    for (dst, value) in WORDS
        .iter()
        .zip([pid, signal].into_iter().chain(regs.iter().copied()))
    {
        dst.store(value, Ordering::Relaxed);
    }
    BUSY.store(false, Ordering::Release);
}
pub fn trace(uid: u32) -> Option<[u8; 112]> {
    if BUSY.swap(true, Ordering::Acquire) {
        return None;
    }
    let owner = OWNER.load(Ordering::Relaxed);
    let mut out = [0; 112];
    for (dst, word) in out
        .chunks_exact_mut(8)
        .zip(WORDS[..2].iter().chain(TRACE.iter()))
    {
        dst.copy_from_slice(&word.load(Ordering::Relaxed).to_le_bytes());
    }
    BUSY.store(false, Ordering::Release);
    (owner != u64::MAX && (uid == 0 || owner == uid as u64)).then_some(out)
}
pub fn core(uid: u32) -> Option<[u8; 532]> {
    if BUSY.swap(true, Ordering::Acquire) {
        return None;
    }
    let owner = OWNER.load(Ordering::Relaxed);
    let words: [u64; 36] = core::array::from_fn(|n| WORDS[n].load(Ordering::Relaxed));
    BUSY.store(false, Ordering::Release);
    if owner == u64::MAX || uid != 0 && uid as u64 != owner {
        return None;
    }
    let mut out = [0u8; 532];
    let (machine, size, count) = if cfg!(target_arch = "aarch64") {
        (183u16, 392u32, 34)
    } else {
        (62, 336, 27)
    };
    out[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    out[16..18].copy_from_slice(&4u16.to_le_bytes());
    out[18..20].copy_from_slice(&machine.to_le_bytes());
    out[20] = 1;
    out[32] = 64;
    out[52] = 64;
    out[54] = 56;
    out[56] = 1;
    // One PT_NOTE containing NT_PRSTATUS, no address space or file contents.
    out[64] = 4;
    out[72] = 120;
    out[96..104].copy_from_slice(&(20 + size as u64).to_le_bytes());
    out[112] = 4;
    out[120] = 5;
    out[124..128].copy_from_slice(&size.to_le_bytes());
    out[128] = 1;
    out[132..136].copy_from_slice(b"CORE");
    out[140] = words[1] as u8;
    out[152] = words[1] as u8;
    out[172..176].copy_from_slice(&(words[0] as u32).to_le_bytes());
    for (i, v) in words[2..2 + count].iter().enumerate() {
        out[252 + i * 8..260 + i * 8].copy_from_slice(&v.to_le_bytes());
    }
    Some(out)
}
