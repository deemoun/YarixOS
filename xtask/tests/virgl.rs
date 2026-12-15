//! Run the kernel probe against a synchronous in-memory device, including
//! rejected commands and corrupt texture readback. No GL runtime required.
use std::{
    cell::{RefCell, RefMut},
    collections::BTreeMap,
    rc::Rc,
};

#[macro_export]
macro_rules! warn { ($($arg:tt)*) => { eprintln!($($arg)*) } }

#[path = "../../kernel/src/drivers/virtio/gpu/virgl.rs"]
mod virgl;

const HDR: usize = 24;
const RESP_OFF: usize = 2048;
const FORMAT_B8G8R8A8: u32 = 1;
mod cmd {
    pub const RESP_OK_NODATA: u32 = 0x1100;
}
#[derive(Debug)]
enum DisplayError {
    Device,
    NoMemory,
}
#[derive(Clone)]
struct DmaBuf(Rc<RefCell<Vec<u32>>>);
impl DmaBuf {
    fn new(n: usize) -> Option<Self> {
        Some(Self(Rc::new(RefCell::new(vec![0; n / 4]))))
    }
    fn pa(&self, offset: usize) -> Self {
        assert_eq!(offset, 0);
        self.clone()
    }
    fn read<T: From<u32>>(&self, i: usize) -> T {
        self.0.borrow()[i / 4].into()
    }
    fn write<T: Into<u64>>(&self, i: usize, x: T) {
        let x = x.into();
        self.0.borrow_mut()[i / 4] = x as u32;
        if size_of::<T>() == 8 {
            self.0.borrow_mut()[i / 4 + 1] = (x >> 32) as u32;
        }
    }
}
fn hdr(b: &DmaBuf, off: usize, op: u32) {
    assert_eq!(off, 0);
    b.0.borrow_mut().fill(0);
    b.write(0, op);
}

struct Ctrl {
    cmd: DmaBuf,
    next_res: u32,
    backing: BTreeMap<u32, DmaBuf>,
    textures: BTreeMap<u32, Vec<u32>>,
    context: bool,
    reject: u32,
}
struct Lock(RefCell<Ctrl>);
impl Lock {
    fn lock(&self) -> RefMut<'_, Ctrl> {
        self.0.borrow_mut()
    }
}
struct VirtioGpu {
    ctrl: Lock,
}
impl VirtioGpu {
    fn attach_backing(
        &self,
        c: &mut Ctrl,
        id: u32,
        mut runs: impl Iterator<Item = (DmaBuf, usize)>,
    ) -> Result<(), DisplayError> {
        let (buf, size) = runs.next().unwrap();
        assert_eq!(size, buf.0.borrow().len() * 4);
        c.backing.insert(id, buf);
        Ok(())
    }
    fn unref(&self, c: &mut Ctrl, id: u32) -> Result<(), DisplayError> {
        c.backing.remove(&id);
        c.textures.remove(&id).unwrap();
        Ok(())
    }
    fn sync_cmd(&self, c: &mut Ctrl, len: usize, resp: usize) -> u32 {
        assert_eq!(resp, 24);
        let b = c.cmd.0.borrow();
        let a = &b[6..len / 4];
        if b[0] == c.reject {
            return 0x1200;
        }
        match b[0] {
            0x200 => {
                assert_eq!(len, 96);
                c.context = true;
            }
            0x201 => {
                assert_eq!(len, 24);
                c.context = false;
            }
            0x202 | 0x203 => {
                assert!(c.context && c.backing.contains_key(&a[0]));
            }
            0x204 => {
                assert_eq!(len, 72);
                c.textures.insert(a[0], vec![0; (a[4] * a[5]) as usize]);
            }
            0x205 => {
                assert_eq!(len, 72);
                c.textures
                    .get_mut(&a[8])
                    .unwrap()
                    .copy_from_slice(&c.backing[&a[8]].0.borrow());
            }
            0x207 => {
                assert!(c.context);
                assert_eq!(&b[1..5], &[1, 1, 0, 1]);
                assert_eq!(a[0] as usize, len - 32);
                if a[2] == 0x00150010 {
                    assert_eq!((a[12], a[13], a[21], a[22]), (4, 1, 2, 1));
                    let src = c.textures[&a[15]].clone();
                    let dst = c.textures.get_mut(&a[6]).unwrap();
                    for (i, p) in dst.iter_mut().enumerate() {
                        let color = src[i / 2];
                        *p = match a[3] {
                            15 => color,
                            271 => {
                                let weight = [0, 1, 3, 4][i];
                                let mut out = 0;
                                for shift in [0, 8, 16, 24] {
                                    let channel = |v: u32| (v >> shift) & 255u32;
                                    out |= ((channel(src[0]) * (4 - weight)
                                        + channel(src[1]) * weight
                                        + 2)
                                        / 4)
                                        << shift;
                                }
                                out
                            }
                            4103 => {
                                assert_eq!(*p, 0xff000000);
                                let mut out = 0xff000000;
                                for shift in [0, 8, 16] {
                                    out |= ((((color >> shift) & 255u32) * (color >> 24) + 127)
                                        / 255)
                                        << shift;
                                }
                                out
                            }
                            _ => panic!("unexpected blit flags"),
                        };
                    }
                    return cmd::RESP_OK_NODATA;
                }
                assert_eq!(a[2], 0x000d0011);
                let pixels = c.textures[&a[8]].clone();
                assert_eq!(pixels.len(), (a[13] * a[14]) as usize);
                c.textures.get_mut(&a[3]).unwrap().copy_from_slice(&pixels);
            }
            0x206 => {
                let mut dst = c.backing[&a[8]].0.borrow_mut();
                dst.copy_from_slice(&c.textures[&a[8]]);
                if c.reject == 1 {
                    *dst.last_mut().unwrap() ^= 1;
                }
            }
            _ => panic!("unexpected opcode"),
        }
        cmd::RESP_OK_NODATA
    }
}
#[test]
fn verify_readback_and_failure_cleanup() {
    assert_eq!(virgl::FEATURE, 1);
    for reject in [0, 1, 0x200, 0x202, 0x204, 0x205, 0x206, 0x207] {
        let gpu = VirtioGpu {
            ctrl: Lock(RefCell::new(Ctrl {
                cmd: DmaBuf::new(4096).unwrap(),
                next_res: 3,
                backing: BTreeMap::new(),
                textures: BTreeMap::new(),
                context: false,
                reject,
            })),
        };
        if reject == 0x200 {
            assert!(gpu.verify_triangle().is_err());
        }
        assert_eq!(gpu.probe_copy().is_ok(), reject == 0);
        for op in 1..=3 {
            assert_eq!(gpu.verify_blit(op).is_ok(), reject == 0);
        }
        let c = gpu.ctrl.lock();
        assert!(!c.context && c.backing.is_empty() && c.textures.is_empty());
    }
}

#[test]
fn reused_pair_sees_new_upload_without_new_resource_names() {
    let gpu = VirtioGpu {
        ctrl: Lock(RefCell::new(Ctrl {
            cmd: DmaBuf::new(4096).unwrap(),
            next_res: 3,
            backing: BTreeMap::new(),
            textures: BTreeMap::new(),
            context: false,
            reject: 0,
        })),
    };
    let buffers = [DmaBuf::new(8).unwrap(), DmaBuf::new(16).unwrap()];
    let mut pair = gpu.create_pair(buffers, [[2, 1], [4, 1]], false).unwrap();
    assert!(!pair.triangles);
    for value in 1..=64u32 {
        pair.buffers[0].write(0, value);
        gpu.draw_pair(&mut pair, 1).unwrap();
        assert_eq!(pair.buffers[1].read::<u32>(4), value);
        let c = gpu.ctrl.lock();
        assert!(c.context);
        assert_eq!(c.textures.len(), 2);
        assert_eq!(c.next_res, 5);
    }
    gpu.release_pair(pair).unwrap();
    let c = gpu.ctrl.lock();
    assert!(!c.context && c.backing.is_empty() && c.textures.is_empty());
}
