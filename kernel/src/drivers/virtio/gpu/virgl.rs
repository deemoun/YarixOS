//! Opt-in offscreen VirGL drawing. Only fixed kernel commands reach
//! the host. The display and cursor resources never enter this context.
use super::{Ctrl, DisplayError, DmaBuf, FORMAT_B8G8R8A8, HDR, RESP_OFF, VirtioGpu, cmd, hdr};

pub(super) const FEATURE: u64 = 1;
const CTX: u32 = 1;
const CREATE: u32 = 0x200;
const DESTROY: u32 = 0x201;
const ATTACH: u32 = 0x202;
const DETACH: u32 = 0x203;
const TEXTURE: u32 = 0x204;
const UPLOAD: u32 = 0x205;
const DOWNLOAD: u32 = 0x206;
const SUBMIT: u32 = 0x207;
const W: u32 = 32;
const H: u32 = 16;
const BYTES: usize = (W * H * 4) as usize;

fn pixel(i: u32) -> u32 {
    0xff00_0000 | (i << 8) | (i & 255)
}

// virtio_gpu_cmd_submit followed by VIRGL_CCMD_RESOURCE_COPY_REGION.
// Level zero, one layer, no offsets. The two lengths count bytes and
// payload dwords respectively.
fn copy_packet(src: u32, dst: u32) -> [u32; 16] {
    [
        56,
        0,
        (13 << 16) | 17,
        dst,
        0,
        0,
        0,
        0,
        src,
        0,
        0,
        0,
        0,
        W,
        H,
        1,
    ]
}

// The display and application contexts never share texture names.
// A cached pair owns both guest backings until UNREF has completed.
pub(crate) struct Pair {
    pub(crate) buffers: [DmaBuf; 2],
    pub(crate) sizes: [[u32; 2]; 2],
    pub(crate) triangles: bool,
    ids: [u32; 2],
    initialized: bool,
}

impl VirtioGpu {
    fn gl_cmd(&self, c: &mut Ctrl, op: u32, words: &[u32]) -> Result<(), DisplayError> {
        assert!(HDR + words.len() * 4 <= RESP_OFF);
        hdr(&c.cmd, 0, op);
        if op != TEXTURE {
            c.cmd.write::<u32>(16, CTX);
        }
        // A fenced submit must finish before the readback can be trusted.
        if op == SUBMIT {
            c.cmd.write::<u32>(4, 1);
            c.cmd.write::<u64>(8, 1);
        }
        for (i, word) in words.iter().enumerate() {
            c.cmd.write::<u32>(HDR + 4 * i, *word);
        }
        let reply = self.sync_cmd(c, HDR + 4 * words.len(), HDR);
        if reply != cmd::RESP_OK_NODATA {
            crate::warn!("virgl: command {:#x} returned {:#x}", op, reply);
            return Err(DisplayError::Device);
        }
        Ok(())
    }

    pub(super) fn probe_copy(&self) -> Result<(), DisplayError> {
        let alloc = || DmaBuf::new(BYTES).ok_or(DisplayError::NoMemory);
        let buffers = [alloc()?, alloc()?];
        for i in 0..W * H {
            buffers[0].write::<u32>(4 * i as usize, pixel(i));
            buffers[1].write::<u32>(4 * i as usize, 0);
        }
        let out = self.texture_job(buffers, [[W, H]; 2], 0)?;
        for i in 0..W * H {
            if out.read::<u32>(4 * i as usize) != pixel(i) {
                return Err(DisplayError::Device);
            }
        }
        Ok(())
    }

    // Verify host scaling independently of the copy probe. Alpha blits
    // use straight RGB over an opaque target, with only RGB written.
    pub(super) fn verify_blit(&self, op: u32) -> Result<(), DisplayError> {
        let a = DmaBuf::new(8).ok_or(DisplayError::NoMemory)?;
        let b = DmaBuf::new(16).ok_or(DisplayError::NoMemory)?;
        let blend = op == 3;
        a.write::<u32>(0, if blend { 0x80ff0000 } else { 0xffff0000 });
        a.write::<u32>(4, 0xff0000ff);
        for i in 0..4 {
            b.write::<u32>(i * 4, 0xff000000);
        }
        let out = self.texture_job([a, b], [[2, 1], [4, 1]], op)?;
        let expected = match op {
            1 => [0xffff0000u32, 0xffff0000, 0xff0000ff, 0xff0000ff],
            2 => [0xffff0000, 0xffbf0040, 0xff4000bf, 0xff0000ff],
            _ => [0xff800000, 0xff800000, 0xff0000ff, 0xff0000ff],
        };
        for (i, v) in expected.into_iter().enumerate() {
            if out.read::<u32>(i * 4) != v {
                return Err(DisplayError::Device);
            }
        }
        Ok(())
    }

    pub(crate) fn texture_job(
        &self,
        buffers: [DmaBuf; 2],
        sizes: [[u32; 2]; 2],
        op: u32,
    ) -> Result<DmaBuf, DisplayError> {
        let mut pair = self.create_pair(buffers, sizes, op == 4)?;
        let result = self.draw_pair(&mut pair, op);
        let out = self.release_pair(pair);
        result?;
        out
    }

    pub(super) fn verify_triangle(&self) -> Result<(), DisplayError> {
        let input = DmaBuf::new(96).ok_or(DisplayError::NoMemory)?;
        let output = DmaBuf::new(1024).ok_or(DisplayError::NoMemory)?;
        let one = 0x3f800000u32;
        let neg = 0xbf800000;
        for (i, (x, y)) in [(neg, neg), (one, neg), (0, one)].into_iter().enumerate() {
            for (j, v) in [x, y, 0, one, one, 0, 0, one].into_iter().enumerate() {
                input.write::<u32>(32 * i + 4 * j, v);
            }
        }
        let out = self.texture_job([input, output], [[24, 1], [16, 16]], 4)?;
        let center = out.read::<u32>(4 * (8 * 16 + 8));
        let corner = out.read::<u32>(4 * (15 * 16));
        if center != 0xffff0000 || corner != 0xff000000 {
            crate::warn!("virgl: triangle center {:#x} corner {:#x}", center, corner);
            return Err(DisplayError::Device);
        }
        Ok(())
    }

    pub(crate) fn create_pair(
        &self,
        buffers: [DmaBuf; 2],
        sizes: [[u32; 2]; 2],
        triangles: bool,
    ) -> Result<Pair, DisplayError> {
        let mut c = self.ctrl.lock();

        let src = c.next_res;
        let dst = src.checked_add(1).ok_or(DisplayError::Device)?;
        c.next_res = dst.checked_add(1).ok_or(DisplayError::Device)?;
        let ids = [src, dst];
        let mut name = [0u32; 18];
        name[0] = 4;
        name[2] = u32::from_le_bytes(*b"yrx0");
        self.gl_cmd(&mut c, CREATE, &name)?;
        let mut created = 0;
        let mut attached = 0;
        let result = (|| {
            for ((id, buf), [w, h]) in ids.into_iter().zip(&buffers).zip(sizes) {
                // PIPE_TEXTURE_2D, render target + sampler view, one mip.
                if triangles && id == src {
                    // PIPE_BUFFER, R8_UNORM, VIRGL_BIND_VERTEX_BUFFER
                    self.gl_cmd(
                        &mut c,
                        TEXTURE,
                        &[id, 0, 64, 1 << 4, w * 4, 1, 1, 1, 0, 0, 0, 0],
                    )?;
                } else {
                    self.gl_cmd(
                        &mut c,
                        TEXTURE,
                        &[id, 2, FORMAT_B8G8R8A8, 0xa, w, h, 1, 1, 0, 0, 0, 0],
                    )?;
                }
                created += 1;
                self.attach_backing(
                    &mut c,
                    id,
                    core::iter::once((buf.pa(0), (w * h * 4) as usize)),
                )?;
                self.gl_cmd(&mut c, ATTACH, &[id, 0])?;
                attached += 1;
            }
            Ok(())
        })();
        if let Err(e) = result {
            let _ = self.cleanup_pair(&mut c, ids, buffers, attached, created);
            return Err(e);
        }
        Ok(Pair {
            buffers,
            sizes,
            triangles,
            ids,
            initialized: false,
        })
    }

    pub(crate) fn draw_pair(&self, pair: &mut Pair, op: u32) -> Result<(), DisplayError> {
        let mut c = self.ctrl.lock();
        let [src, dst] = pair.ids;
        let sizes = pair.sizes;
        let transfer = |id, [w, h]: [u32; 2]| [0, 0, 0, w, h, 1, 0, 0, id, 0, w * 4, 0];
        if pair.triangles {
            let n = sizes[0][0] * 4;
            self.gl_cmd(&mut c, UPLOAD, &[0, 0, 0, n, 1, 1, 0, 0, src, 0, 0, 0])?;
            let mut stream = Stream::new();
            stream.draw(src, dst, sizes[1], n / 32, !pair.initialized);
            self.gl_cmd(&mut c, SUBMIT, stream.finish())?;
            pair.initialized = true;
        } else {
            self.gl_cmd(&mut c, UPLOAD, &transfer(src, sizes[0]))?;
            if op == 0 {
                self.gl_cmd(&mut c, SUBMIT, &copy_packet(src, dst))?;
            } else {
                let [[sw, sh], [dw, dh]] = sizes;
                let flags = match op {
                    1 => 15,            // RGBA, nearest
                    2 => 15 | (1 << 8), // linear
                    3 => {
                        self.gl_cmd(&mut c, UPLOAD, &transfer(dst, sizes[1]))?;
                        7 | (1 << 12) // RGB, alpha blend
                    }
                    _ => return Err(DisplayError::Device),
                };
                let fmt = FORMAT_B8G8R8A8;
                let packet = [
                    88,
                    0,
                    (21 << 16) | 16,
                    flags,
                    0,
                    0,
                    dst,
                    0,
                    fmt,
                    0,
                    0,
                    0,
                    dw,
                    dh,
                    1,
                    src,
                    0,
                    fmt,
                    0,
                    0,
                    0,
                    sw,
                    sh,
                    1,
                ];
                self.gl_cmd(&mut c, SUBMIT, &packet)?;
            }
        }
        self.gl_cmd(&mut c, DOWNLOAD, &transfer(dst, sizes[1]))?;
        Ok(())
    }

    pub(crate) fn release_pair(&self, pair: Pair) -> Result<DmaBuf, DisplayError> {
        let mut c = self.ctrl.lock();
        // Release bindings while the resources and shader programs still exist.
        let mut unbind = Ok(());
        if pair.initialized {
            let mut stream = Stream::new();
            stream.emit(31, &[0, 0]);
            stream.emit(31, &[0, 1]);
            stream.emit(5, &[0, 0]);
            stream.emit(6, &[]);
            unbind = self.gl_cmd(&mut c, SUBMIT, stream.finish());
        }
        let cleanup = self.cleanup_pair(&mut c, pair.ids, pair.buffers, 2, 2);
        unbind.and(cleanup)
    }
    fn cleanup_pair(
        &self,
        c: &mut Ctrl,
        ids: [u32; 2],
        buffers: [DmaBuf; 2],
        attached: usize,
        created: usize,
    ) -> Result<DmaBuf, DisplayError> {
        let mut cleanup = Ok(());
        for id in &ids[..attached] {
            cleanup = cleanup.and(self.gl_cmd(c, DETACH, &[*id, 0]));
        }
        cleanup = cleanup.and(self.gl_cmd(c, DESTROY, &[]));
        let mut output = None;
        for (i, buf) in buffers.into_iter().enumerate() {
            if i < created && self.unref(c, ids[i]).is_err() {
                // Host may still reference this backing. Keep its page pinned.
                core::mem::forget(buf);
                cleanup = Err(DisplayError::Device);
            } else if i == 1 {
                output = Some(buf);
            }
        }
        cleanup?;
        output.ok_or(DisplayError::Device)
    }
}

// Fixed TGSI program. Guest input consists exclusively of vertex data.
// Stream storage is bounded by the command DMA response offset.
struct Stream {
    words: [u32; 384],
    used: usize,
}
impl Stream {
    fn new() -> Self {
        Self {
            words: [0; 384],
            used: 2,
        }
    }
    fn emit(&mut self, op: u32, args: &[u32]) {
        self.words[self.used] = op | ((args.len() as u32) << 16);
        self.used += 1;
        self.words[self.used..self.used + args.len()].copy_from_slice(args);
        self.used += args.len();
    }
    fn shader(&mut self, id: u32, stage: u32, text: &[u8]) {
        let mut data = [0u32; 64];
        data[..5].copy_from_slice(&[id, stage, text.len() as u32, 128, 0]);
        for (i, b) in text.iter().enumerate() {
            data[5 + i / 4] |= (*b as u32) << ((i % 4) * 8);
        }
        self.emit(0x401, &data[..5 + text.len().div_ceil(4)]);
        self.emit(31, &[id, stage]);
    }
    fn draw(&mut self, src: u32, dst: u32, [w, h]: [u32; 2], count: u32, init: bool) {
        const ONE: u32 = 0x3f800000;
        if init {
            // Surface, blend, rasterizer, depth/stencil and two float4 attributes.
            self.emit(0x801, &[1, dst, 1, 0, 0]);
            self.emit(5, &[1, 0, 1]);
            self.emit(0x101, &[2, 0, 0, 15 << 27, 0, 0, 0, 0, 0, 0, 0]);
            self.emit(0x102, &[2]);
            self.emit(0x201, &[3, 2, ONE, 0, 0, ONE, 0, 0, 0]);
            self.emit(0x202, &[3]);
            self.emit(0x301, &[4, 0, 0, 0, 0]);
            self.emit(0x302, &[4]);
            self.emit(0x501, &[5, 0, 0, 0, 31, 16, 0, 0, 31]);
            self.emit(0x502, &[5]);
            self.emit(6, &[32, 0, src]);
            self.shader(6,0,b"VERT\nDCL IN[0]\nDCL IN[1]\nDCL OUT[0], POSITION\nDCL OUT[1], GENERIC[0]\nMOV OUT[0], IN[0]\nMOV OUT[1], IN[1]\nEND\n\0");
            self.shader(7,1,b"FRAG\nDCL IN[0], GENERIC[0], LINEAR\nDCL OUT[0], COLOR[0]\nMOV OUT[0], IN[0]\nEND\n\0");
            // Encode positive integer / 2 in IEEE binary32 without kernel FP.
            let half = |n: u32| {
                let k = n.ilog2();
                ((126 + k) << 23) | ((n << (23 - k)) & 0x7fffff)
            };
            self.emit(
                4,
                &[
                    0,
                    half(w),
                    half(h),
                    0x3f000000,
                    half(w),
                    half(h),
                    0x3f000000,
                ],
            );
        }
        self.emit(7, &[4, 0, 0, 0, ONE, 0, 0, 0]);
        self.emit(8, &[0, count, 4, 0, 1, 0, 0, 0, 0, 0, count - 1, 0]);
    }
    fn finish(&mut self) -> &[u32] {
        self.words[0] = ((self.used - 2) * 4) as u32;
        &self.words[..self.used]
    }
}
