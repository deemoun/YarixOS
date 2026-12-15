//! 16-bit ModR/M addressing. Byte registers 4..7 are AH..BH.
use super::*;
const C: u16 = 1;
const P: u16 = 4;
const A: u16 = 16;
const Z: u16 = 64;
const S: u16 = 128;
const D: u16 = 1024;
const O: u16 = 2048;
#[derive(Clone, Copy)]
pub(super) enum Operand {
    Reg(usize),
    Mem(u16, u16),
}
use Operand::*;
impl Cpu {
    pub(super) fn operand(&mut self, m: u8, over: Option<u16>) -> Result<Operand> {
        let i = (m & 7) as usize;
        if m >= 192 {
            return Ok(Reg(i));
        }
        let [_, _, _, bx, _, bp, si, di] = self.reg;
        let (base, stack) = match i {
            0 => (bx.wrapping_add(si), false),
            1 => (bx.wrapping_add(di), false),
            2 => (bp.wrapping_add(si), true),
            3 => (bp.wrapping_add(di), true),
            4 => (si, false),
            5 => (di, false),
            6 if m < 64 => (self.imm()?, false),
            6 => (bp, true),
            _ => (bx, false),
        };
        let disp = match m >> 6 {
            1 => self.byte()? as i8 as u16,
            2 => self.imm()?,
            _ => 0,
        };
        Ok(Mem(
            over.unwrap_or(if stack { self.image.ss } else { self.image.ds }),
            base.wrapping_add(disp),
        ))
    }
    pub(super) fn get(&self, x: Operand, w: bool) -> Result<u16> {
        Ok(match x {
            Reg(i) if !w => (self.reg[i & 3] >> ((i >> 2) * 8)) & 255,
            Reg(i) => self.reg[i],
            Mem(s, p) => {
                let b = self.seg(s)?.bytes;
                if w {
                    word(b, p as usize)?
                } else {
                    *b.get(p as usize).ok_or(Error::Address)? as u16
                }
            }
        })
    }
    pub(super) fn put(&mut self, x: Operand, w: bool, v: u16) -> Result<()> {
        match x {
            Reg(i) if !w => {
                let shift = (i >> 2) * 8;
                self.reg[i & 3] = (self.reg[i & 3] & !(255 << shift)) | ((v & 255) << shift)
            }
            Reg(i) => self.reg[i] = v,
            Mem(s, p) => {
                let n = if w { 2 } else { 1 };
                self.buffer((s, p), n)?
                    .copy_from_slice(&v.to_le_bytes()[..n]);
            }
        }
        Ok(())
    }
    fn calc(&mut self, k: u8, a: u16, b: u16, w: bool) -> u16 {
        let sign = if w { 0x8000 } else { 0x80 };
        let mask = if w { 65535 } else { 255 };
        let carry = (self.flags & C) as i32;
        let l = a as i32;
        let r = b as i32;
        let full = match k {
            0 => l + r,
            1 => l | r,
            2 => l + r + carry,
            3 => l - r - carry,
            4 => l & r,
            5 | 7 => l - r,
            _ => l ^ r,
        };
        let v = (full & mask) as u16;
        self.flags &= !(C | P | A | Z | S | O);
        if full < 0 || full > mask {
            self.flags |= C
        }
        if v == 0 {
            self.flags |= Z
        }
        if v & sign != 0 {
            self.flags |= S
        }
        if (v as u8).count_ones().is_multiple_of(2) {
            self.flags |= P
        }
        if matches!(k, 0 | 2 | 3 | 5 | 7) {
            let sub = matches!(k, 3 | 5 | 7);
            if (a ^ b ^ v) & 16 != 0 {
                self.flags |= A
            }
            if ((a ^ b) & sign != 0) == sub && (a ^ v) & sign != 0 {
                self.flags |= O
            }
        }
        v
    }
    fn condition(&self, k: u8) -> bool {
        let f = self.flags;
        let less = (f & S != 0) != (f & O != 0);
        let yes = match (k & 15) >> 1 {
            0 => f & O != 0,
            1 => f & C != 0,
            2 => f & Z != 0,
            3 => f & (C | Z) != 0,
            4 => f & S != 0,
            5 => f & P != 0,
            6 => less,
            _ => less || f & Z != 0,
        };
        yes != (k & 1 != 0)
    }
    fn immediate(&mut self, w: bool) -> Result<u16> {
        if w {
            self.imm()
        } else {
            Ok(self.byte()? as u16)
        }
    }
    fn segment(&self, n: u8) -> Result<u16> {
        match n {
            0 => Ok(self.es),
            1 => Ok(self.image.cs),
            2 => Ok(self.image.ss),
            3 => Ok(self.image.ds),
            _ => Err(Error::Selector),
        }
    }
    fn set_segment(&mut self, n: u8, v: u16) -> Result<()> {
        if v != 0 {
            self.seg(v)?;
        }
        match n {
            0 => self.es = v,
            3 => self.image.ds = v,
            _ => return Err(Error::Selector),
        }
        Ok(())
    }
    fn wide(&self, i: usize) -> u32 {
        (self.upper[i] as u32) << 16 | self.reg[i] as u32
    }
    fn set_wide(&mut self, i: usize, v: u32) {
        self.reg[i] = v as u16;
        self.upper[i] = (v >> 16) as u16
    }
    // Register-only 386 operations used by 16-bit Pascal LongInt helpers.
    fn wide_op(&mut self, over: Option<u16>) -> Result<()> {
        let op = self.byte()?;
        if op == 0x99 {
            self.set_wide(2, ((self.wide(0) as i32) >> 31) as u32);
            return Ok(());
        }
        let sub = if op == 15 { self.byte()? } else { 0 };
        let m = self.byte()?;
        if matches!(op, 0x89 | 0x8b) {
            let j = (m >> 3 & 7) as usize;
            let r = self.operand(m, over)?;
            match (r, op) {
                (Mem(s, p), 0x8b) => {
                    let x =
                        self.read_at((s, p), 0)? as u32 | ((self.read_at((s, p), 2)? as u32) << 16);
                    self.set_wide(j, x)
                }
                (Mem(s, p), _) => {
                    let bytes = self.wide(j).to_le_bytes();
                    self.buffer((s, p), 4)?.copy_from_slice(&bytes)
                }
                (Reg(i), 0x8b) => self.set_wide(j, self.wide(i)),
                (Reg(i), _) => self.set_wide(i, self.wide(j)),
            }
            return Ok(());
        }
        if m < 192 {
            return Err(Error::Opcode(op));
        }
        let i = (m & 7) as usize;
        let j = ((m >> 3) & 7) as usize;
        let x = self.wide(i);
        let y = self.wide(j);
        match op {
            0x31 | 0x01 => {
                let v = if op == 1 { x.wrapping_add(y) } else { x ^ y };
                self.set_wide(i, v);
                self.flags &= !(C | P | A | Z | S | O);
                if v == 0 {
                    self.flags |= Z
                }
                if v >> 31 != 0 {
                    self.flags |= S
                }
                if (v as u8).count_ones() % 2 == 0 {
                    self.flags |= P
                }
                if op == 1 {
                    if v < x {
                        self.flags |= C
                    }
                    if (x ^ v) & (y ^ v) & 0x80000000 != 0 {
                        self.flags |= O
                    }
                    if (x ^ y ^ v) & 16 != 0 {
                        self.flags |= A
                    }
                }
            }
            0xf7 if j == 5 => {
                let v = (self.wide(0) as i32 as i64) * (x as i32 as i64);
                self.set_wide(0, v as u32);
                self.set_wide(2, (v >> 32) as u32);
                self.flags &= !(C | O);
                if v != v as i32 as i64 {
                    self.flags |= C | O
                }
            }
            0xf7 if j == 7 => {
                let a = ((self.wide(2) as i64) << 32) | self.wide(0) as i64;
                let b = x as i32 as i64;
                let q = a
                    .checked_div(b)
                    .and_then(|v| i32::try_from(v).ok())
                    .ok_or(Error::Divide)?;
                self.set_wide(0, q as u32);
                self.set_wide(2, (a % b) as u32)
            }
            0x0f | 0xc1 | 0xd3 => {
                let n = if op == 0xd3 {
                    self.reg[1] as u8
                } else {
                    self.byte()?
                } & 31;
                if n == 0 {
                    return Ok(());
                }
                let (v, c) = match (op, sub, j) {
                    (15, 0xac, _) => (x >> n | y << (32 - n), x >> (n - 1)),
                    (15, 0xa4, _) => (x << n | y >> (32 - n), x >> (32 - n)),
                    (_, 0, 4) => (x << n, x >> (32 - n)),
                    (_, 0, 5) => (x >> n, x >> (n - 1)),
                    (_, 0, 7) => (((x as i32) >> n) as u32, x >> (n - 1)),
                    _ => return Err(Error::Opcode(op)),
                };
                self.set_wide(i, v);
                self.flags = (self.flags & !(C | Z | P | O | S))
                    | (c as u16 & 1)
                    | if v == 0 { Z } else { 0 }
                    | if v >> 31 != 0 { S } else { 0 }
                    | if (v as u8).count_ones() % 2 == 0 {
                        P
                    } else {
                        0
                    }
                    | if n == 1 && (x ^ v) >> 31 != 0 { O } else { 0 };
            }
            _ => return Err(Error::Opcode(op)),
        }
        Ok(())
    }
    pub(super) fn instruction(&mut self, mut op: u8, host: &mut impl Host) -> Result<()> {
        let mut over = None;
        let mut rep = 0;
        for _ in 0..15 {
            match op {
                0x26 | 0x2e | 0x36 | 0x3e => over = Some(self.segment((op >> 3) & 3)?),
                0xf2 | 0xf3 => rep = op,
                _ => break,
            }
            op = self.byte()?;
        }
        let w = op & 1 != 0;
        let ds = over.unwrap_or(self.image.ds);
        if rep != 0 && !matches!(op,0xa4..=0xa7|0xaa..=0xaf) {
            return Err(Error::Opcode(op));
        }
        match op {
            0x66 => return self.wide_op(over),
            0xc8 => {
                let bytes = self.imm()?;
                let nesting = self.byte()? & 31;
                self.push(self.reg[5])?;
                let base = self.reg[4];
                for i in 1..nesting {
                    let off = self.reg[5].wrapping_sub(2 * i as u16);
                    self.push(self.get(Mem(self.image.ss, off), true)?)?;
                }
                if nesting != 0 {
                    self.push(base)?;
                }
                self.reg[5] = base;
                self.reg[4] = base.wrapping_sub(bytes);
            }
            0x9e => self.flags = (self.flags & !0xd5) | ((self.reg[0] >> 8) & 0xd5),
            0x9f => self.put(Reg(4), false, self.flags & 0xd5 | 2)?,
            0xf5 => self.flags ^= C,
            0xd7 => {
                let addr = self.reg[3].wrapping_add(self.reg[0] & 255);
                self.put(Reg(0), false, self.get(Mem(ds, addr), false)?)?;
            }
            0x0f => {
                let sub = self.byte()?;
                match sub {
                    // VERR, VERW and LSL query a guest selector without faulting
                    // on invalid or released handles. LSL reports an inclusive limit.
                    0x00 | 0x03 => {
                        let m = self.byte()?;
                        let i = ((m >> 3) & 7) as usize;
                        if sub == 0 && !matches!(i, 4 | 5) {
                            return Err(Error::Opcode(sub));
                        }
                        let rm = self.operand(m, over)?;
                        let selector = self.get(rm, true)?;
                        self.flags &= !Z;
                        if let Ok(seg) = self.seg(selector)
                            && !seg.bytes.is_empty()
                            && (sub == 3 || i == 4 || seg.data)
                        {
                            let limit = seg.bytes.len() - 1;
                            if sub == 3 {
                                self.reg[i] = limit as u16
                            }
                            self.flags |= Z;
                        }
                    }
                    0x80..=0x8f => {
                        let rel = self.imm()?;
                        if self.condition(sub) {
                            self.image.ip = self.image.ip.wrapping_add(rel);
                        }
                    }
                    0x90..=0x9f | 0xaf | 0xb6 | 0xbe => {
                        let m = self.byte()?;
                        let rm = self.operand(m, over)?;
                        let i = ((m >> 3) & 7) as usize;
                        if sub < 0xa0 {
                            self.put(rm, false, self.condition(sub) as u16)?;
                        } else if sub == 0xaf {
                            self.reg[i] = self.imul(self.reg[i], self.get(rm, true)?);
                        } else {
                            let v = self.get(rm, false)?;
                            self.reg[i] = if sub == 0xbe { v as i8 as u16 } else { v };
                        }
                    }
                    _ => return Err(Error::Opcode(sub)),
                }
            }
            0x06 => self.push(self.es)?,
            0x0e => self.push(self.image.cs)?,
            0x16 => self.push(self.image.ss)?,
            0x07 | 0x1f => {
                let v = self.pop()?;
                self.set_segment((op >> 3) & 3, v)?;
            }
            0x40..=0x4f => {
                let i = (op & 7) as usize;
                let c = self.flags & C;
                self.reg[i] = self.calc(if op < 0x48 { 0 } else { 5 }, self.reg[i], 1, true);
                self.flags = self.flags & !C | c;
            }
            0x60 => {
                for x in self.reg {
                    self.push(x)?;
                }
            }
            0x61 => {
                for i in (0..8).rev() {
                    let v = self.pop()?;
                    if i != 4 {
                        self.reg[i] = v
                    }
                }
            }
            0x70..=0x7f | 0xeb | 0xe0..=0xe3 => {
                let d = self.byte()? as i8;
                let take = match op {
                    0xeb => true,
                    0xe3 => self.reg[1] == 0,
                    0xe0..=0xe2 => {
                        self.reg[1] = self.reg[1].wrapping_sub(1);
                        self.reg[1] != 0
                            && (op == 0xe2 || self.condition(if op == 0xe1 { 4 } else { 5 }))
                    }
                    _ => self.condition(op),
                };
                if take {
                    self.image.ip = self.image.ip.wrapping_add_signed(d as i16)
                }
            }
            0x91..=0x97 => self.reg.swap(0, (op & 7) as usize),
            0x98 => self.reg[0] = self.reg[0] as i8 as u16,
            0x99 => self.reg[2] = (self.reg[0] as i16 >> 15) as u16,
            0xd8..=0xdf => self.x87(op, over)?,
            0x9c => self.push(self.flags | 2)?,
            0x9d => self.flags = self.pop()? & 0xcd5,
            0xf8 => self.flags &= !C,
            0xf9 => self.flags |= C,
            0xfc => self.flags &= !D,
            0xfd => self.flags |= D,
            0xb0..=0xb7 => {
                let v = self.byte()?;
                self.put(Reg((op & 7) as usize), false, v as u16)?;
            }
            0xa0..=0xa3 => {
                let r = Mem(ds, self.imm()?);
                let (dst, src) = if op & 2 == 0 {
                    (Reg(0), r)
                } else {
                    (r, Reg(0))
                };
                self.put(dst, w, self.get(src, w)?)?;
            }
            0xa4..=0xa7 | 0xaa..=0xaf => {
                let step = if w { 2 } else { 1 };
                let step = if self.flags & D != 0 { -step } else { step };
                while rep == 0 || self.reg[1] != 0 {
                    self.remaining = self.remaining.checked_sub(1).ok_or(Error::Budget)?;
                    let src = Mem(ds, self.reg[6]);
                    let dst = Mem(self.es, self.reg[7]);
                    match op & 0xfe {
                        0xa4 => self.put(dst, w, self.get(src, w)?)?,
                        0xaa => self.put(dst, w, self.get(Reg(0), w)?)?,
                        0xac => self.put(Reg(0), w, self.get(src, w)?)?,
                        _ => {
                            self.calc(
                                7,
                                self.get(if op < 0xaa { src } else { Reg(0) }, w)?,
                                self.get(dst, w)?,
                                w,
                            );
                        }
                    }
                    if matches!(op, 0xa4..=0xa7 | 0xac | 0xad) {
                        self.reg[6] = self.reg[6].wrapping_add_signed(step)
                    }
                    if !matches!(op, 0xac | 0xad) {
                        self.reg[7] = self.reg[7].wrapping_add_signed(step)
                    }
                    if rep == 0 {
                        break;
                    }
                    self.reg[1] -= 1;
                    if matches!(op, 0xa6 | 0xa7 | 0xae | 0xaf)
                        && (self.flags & Z != 0) != (rep == 0xf3)
                    {
                        break;
                    }
                }
            }
            0x04 | 0x05 | 0x0c | 0x0d | 0x14 | 0x15 | 0x1c | 0x1d | 0x24 | 0x25 | 0x2c | 0x2d
            | 0x34 | 0x35 | 0x3c | 0x3d | 0xa8 | 0xa9 => {
                let b = self.immediate(w)?;
                let k = if op >= 0xa8 { 4 } else { op >> 3 };
                let v = self.calc(k, self.get(Reg(0), w)?, b, w);
                if op < 0x38 {
                    self.put(Reg(0), w, v)?;
                }
            }
            0x00..=0x3b if op & 7 <= 3 => {
                let m = self.byte()?;
                let rm = self.operand(m, over)?;
                let r = Reg(((m >> 3) & 7) as usize);
                let (dst, src) = if op & 2 == 0 { (rm, r) } else { (r, rm) };
                let v = self.calc(op >> 3, self.get(dst, w)?, self.get(src, w)?, w);
                if op < 0x38 {
                    self.put(dst, w, v)?;
                }
            }
            0x80
            | 0x81
            | 0x83..=0x8e
            | 0xc4..=0xc7
            | 0x69
            | 0x6b
            | 0x8f
            | 0xc0..=0xc1
            | 0xd0..=0xd3
            | 0xf6..=0xf7
            | 0xfe..=0xff => {
                let m = self.byte()?;
                let k = (m >> 3) & 7;
                let r = Reg(k as usize);
                let rm = self.operand(m, over)?;
                match op {
                    0x69 | 0x6b => {
                        let n = if op == 0x69 {
                            self.imm()?
                        } else {
                            self.byte()? as i8 as u16
                        };
                        self.reg[k as usize] = self.imul(self.get(rm, true)?, n);
                    }
                    0x8f if k == 0 => {
                        let value = self.pop()?;
                        self.put(rm, true, value)?;
                    }
                    0xfe | 0xff if k <= 1 => {
                        let carry = self.flags & C;
                        let v = self.calc(k * 5, self.get(rm, w)?, 1, w);
                        self.flags = self.flags & !C | carry;
                        self.put(rm, w, v)?;
                    }
                    0xc0..=0xc1 | 0xd0..=0xd3 => {
                        let count = match op {
                            0xc0 | 0xc1 => self.byte()?,
                            0xd0 | 0xd1 => 1,
                            _ => self.reg[1] as u8,
                        } & 31;
                        if count != 0 {
                            let v = self.shift(k, self.get(rm, w)?, count, w);
                            self.put(rm, w, v)?;
                        }
                    }
                    0xf6 | 0xf7 => {
                        let v = self.get(rm, w)?;
                        match k {
                            0 => {
                                let b = self.immediate(w)?;
                                self.calc(4, v, b, w);
                            }
                            2 => self.put(rm, w, !v)?,
                            3 => {
                                let neg = self.calc(5, 0, v, w);
                                self.put(rm, w, neg)?;
                            }
                            4..=7 => self.product(k, v, w)?,
                            _ => return Err(Error::Opcode(op)),
                        }
                    }
                    0x80 | 0x81 | 0x83 => {
                        let b = if op == 0x83 {
                            self.byte()? as i8 as u16
                        } else {
                            self.immediate(w)?
                        };
                        let v = self.calc(k, self.get(rm, w)?, b, w);
                        if k != 7 {
                            self.put(rm, w, v)?;
                        }
                    }
                    0x84 | 0x85 => {
                        self.calc(4, self.get(rm, w)?, self.get(r, w)?, w);
                    }
                    0x86 | 0x87 => {
                        let v = self.get(rm, w)?;
                        self.put(rm, w, self.get(r, w)?)?;
                        self.put(r, w, v)?;
                    }
                    0x88 | 0x89 => self.put(rm, w, self.get(r, w)?)?,
                    0x8a | 0x8b => self.put(r, w, self.get(rm, w)?)?,
                    0x8c => self.put(rm, true, self.segment(k)?)?,
                    0x8e => self.set_segment(k, self.get(rm, true)?)?,
                    0xc6 | 0xc7 if k == 0 => {
                        let v = self.immediate(w)?;
                        self.put(rm, w, v)?;
                    }
                    0xff if k == 6 => self.push(self.get(rm, true)?)?,
                    0xff if k == 2 || k == 4 => {
                        let v = self.get(rm, true)?;
                        if k == 2 {
                            self.push(self.image.ip)?;
                        }
                        self.image.ip = v;
                    }
                    0x8d | 0xc4 | 0xc5 | 0xff => {
                        let Mem(s, p) = rm else {
                            return Err(Error::Opcode(op));
                        };
                        if op == 0x8d {
                            self.put(r, true, p)?;
                        } else {
                            let off = self.get(rm, true)?;
                            let sel = word(&self.seg(s)?.bytes, p as usize + 2)?;
                            if op == 0xff && k == 3 {
                                self.far(sel, off, host)?;
                            } else if op == 0xff && k == 5 {
                                self.far_jump(sel, off, host)?;
                            } else if op == 0xc4 || op == 0xc5 {
                                self.set_segment(if op == 0xc4 { 0 } else { 3 }, sel)?;
                                self.put(r, true, off)?;
                            } else {
                                return Err(Error::Opcode(op));
                            }
                        }
                    }
                    _ => return Err(Error::Opcode(op)),
                }
            }
            _ => return Err(Error::Opcode(op)),
        }
        Ok(())
    }
    pub(super) fn far_jump(&mut self, sel: u16, off: u16, host: &mut impl Host) -> Result<()> {
        // An import thunk tail-jumps with its caller's return address still stacked.
        if sel == GATE {
            let ip = self.pop()?;
            let cs = self.pop()?;
            self.api(off, host)?;
            self.image.cs = cs;
            self.image.ip = ip;
        } else {
            self.image.cs = sel;
            self.image.ip = off;
        }
        Ok(())
    }
    pub(super) fn far(&mut self, sel: u16, off: u16, host: &mut impl Host) -> Result<()> {
        if sel == GATE {
            return self.api(off, host);
        }
        self.push(self.image.cs)?;
        self.push(self.image.ip)?;
        self.image.cs = sel;
        self.image.ip = off;
        Ok(())
    }
}

impl Cpu {
    fn overflow_product(&mut self, overflow: bool) {
        self.flags &= !(C | O);
        if overflow {
            self.flags |= C | O;
        }
    }
    fn imul(&mut self, a: u16, b: u16) -> u16 {
        let n = a as i16 as i32 * b as i16 as i32;
        self.overflow_product(i16::try_from(n).is_err());
        n as u16
    }
    // Use a wider signed intermediate so MIN / -1 faults instead of panicking.
    fn product(&mut self, k: u8, v: u16, w: bool) -> Result<()> {
        let bits = if w { 16 } else { 8 };
        let mask = (1i64 << bits) - 1;
        let signed = k & 1 != 0;
        let extend = |x: i64, b: u32| if signed { x << (64 - b) >> (64 - b) } else { x };
        let divisor = extend(v as i64, bits);
        let ax = self.reg[0] as i64;
        let (lo, hi) = if k < 6 {
            let p = extend(ax & mask, bits) * divisor;
            self.overflow_product(extend(p & mask, bits) != p);
            (p, p >> bits)
        } else {
            if divisor == 0 {
                return Err(Error::Divide);
            }
            let full = if w {
                ax | ((self.reg[2] as i64) << 16)
            } else {
                ax
            };
            let n = extend(full, bits * 2);
            let q = n / divisor;
            if extend(q & mask, bits) != q {
                return Err(Error::Divide);
            }
            (q, n % divisor)
        };
        self.put(Reg(0), w, lo as u16)?;
        self.put(Reg(if w { 2 } else { 4 }), w, hi as u16)
    }
    fn shift(&mut self, k: u8, mut v: u16, n: u8, w: bool) -> u16 {
        let sign = if w { 0x8000 } else { 0x80 };
        let mask = sign | (sign - 1);
        let old = v;
        let mut carry = self.flags & C;
        for _ in 0..n {
            let next = if k & 1 == 0 {
                (v & sign != 0) as u16
            } else {
                v & 1
            };
            v = match k {
                0 => v << 1 | next,
                1 => (v >> 1) | (next * sign),
                2 => v << 1 | carry,
                3 => (v >> 1) | (carry * sign),
                4 | 6 => v << 1,
                5 => v >> 1,
                _ => v >> 1 | (v & sign),
            } & mask;
            carry = next;
        }
        if k >= 4 {
            self.calc(4, v, v, w);
        }
        self.flags = self.flags & !C | carry;
        if n == 1 {
            let overflow = match k {
                1 | 3 => (v ^ (v << 1)) & sign != 0,
                5 => old & sign != 0,
                7 => false,
                _ => (v & sign != 0) != (carry != 0),
            };
            self.flags = self.flags & !O | if overflow { O } else { 0 };
        }
        v
    }
}
