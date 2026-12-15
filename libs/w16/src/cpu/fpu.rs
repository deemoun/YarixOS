//! Binary64 helpers for the interpreter's partial x87 instruction set.
pub(super) fn log2(x: f64) -> f64 {
    if x == 0. {
        return f64::NEG_INFINITY;
    }
    if x < 0. {
        return f64::NAN;
    }
    if !x.is_finite() {
        return x;
    }
    if x.is_subnormal() {
        return log2(x * 4503599627370496.) - 52.;
    }
    let exp = ((x.to_bits() >> 52) as i32) - 1023;
    let m = f64::from_bits((x.to_bits() & ((1 << 52) - 1)) | (1023 << 52));
    // log(m) = 2 atanh((m-1)/(m+1)), with 1 <= m < 2.
    let z = (m - 1.) / (m + 1.);
    let mut t = z;
    let mut sum = z;
    for i in 1..18 {
        t *= z * z;
        sum += t / (2 * i + 1) as f64;
    }
    exp as f64 + 2. * sum * core::f64::consts::LOG2_E
}

pub(super) fn extended(b: &[u8]) -> f64 {
    let m = u64::from_le_bytes(b[..8].try_into().unwrap());
    let sign_exp = u16::from_le_bytes([b[8], b[9]]);
    let e = (sign_exp & 32767) as i32 - 16383;
    let x = if m == 0 {
        0.
    } else if e == 16384 && m != 1 << 63 {
        f64::NAN
    } else if e > 1023 {
        f64::INFINITY
    } else if e < -1075 {
        0.
    } else {
        let k = e.max(-1022);
        (m as f64 / 9223372036854775808.)
            * f64::from_bits(((k + 1023) as u64) << 52)
            * f64::from_bits(((e - k + 1023) as u64) << 52)
    };
    if sign_exp & 32768 != 0 { -x } else { x }
}
pub(super) fn store_extended(v: f64) -> [u8; 10] {
    let bits = v.to_bits();
    let e = (bits >> 52) & 2047;
    let mut m = (bits & ((1 << 52) - 1)) << 11;
    let exp = if e == 0 && m == 0 {
        0
    } else if e == 0 {
        let shift = m.leading_zeros();
        m <<= shift;
        16383 - 1022 - shift as u16
    } else {
        m |= 1 << 63;
        if e == 2047 {
            32767
        } else {
            e as u16 + 16383 - 1023
        }
    };
    let mut b = [0; 10];
    b[..8].copy_from_slice(&m.to_le_bytes());
    b[8..].copy_from_slice(&(exp | ((bits >> 48) as u16 & 32768)).to_le_bytes());
    b
}

use super::{Cpu, Error, Result, alu::Operand::*};
impl Cpu {
    pub(super) fn x87(&mut self, op: u8, over: Option<u16>) -> Result<()> {
        match op {
            0xdb if self.seg(self.image.cs)?.bytes.get(self.image.ip as usize) == Some(&0xe2) => {
                self.byte()?;
                self.user.fpu_status &= !0xff;
            }
            0xdb if self.seg(self.image.cs)?.bytes.get(self.image.ip as usize) == Some(&0xe3) => {
                self.byte()?;
                self.user.fp.clear();
                self.user.fpu_status = 0;
                self.user.fpu_control = 0x37f;
            }
            0xd8 => {
                let m = self.byte()?;
                let r = self.operand(m, over)?;
                let n = self.user.fp.len();
                let y = match r {
                    Reg(i) if i < n => self.user.fp[n - 1 - i],
                    Mem(s, o) => f32::from_bits(
                        self.read_at((s, o), 0)? as u32 | ((self.read_at((s, o), 2)? as u32) << 16),
                    ) as f64,
                    _ => return Err(Error::Opcode(op)),
                };
                let v = self.user.fp.last_mut().ok_or(Error::Opcode(op))?;
                let x = *v;
                match m >> 3 & 7 {
                    0 => *v = x + y,
                    1 => *v = x * y,
                    4 => *v = x - y,
                    5 => *v = y - x,
                    6 => *v = x / y,
                    7 => *v = y / x,
                    k => {
                        self.user.fpu_status = (self.user.fpu_status & !0x4500)
                            | if x.is_nan() || y.is_nan() {
                                0x4500
                            } else if x == y {
                                0x4000
                            } else if x < y {
                                0x100
                            } else {
                                0
                            };
                        if k == 3 {
                            self.user.fp.pop();
                        }
                    }
                }
            }
            0xde if self.seg(self.image.cs)?.bytes.get(self.image.ip as usize) == Some(&0xd9) => {
                self.byte()?;
                let a = self.user.fp.pop().ok_or(Error::Opcode(op))?;
                let b = self.user.fp.pop().ok_or(Error::Opcode(op))?;
                self.user.fpu_status = (self.user.fpu_status & !0x4500)
                    | if a.is_nan() || b.is_nan() {
                        0x4500
                    } else if a == b {
                        0x4000
                    } else if a < b {
                        0x100
                    } else {
                        0
                    };
            }
            0xde => {
                let m = self.byte()?;
                let n = self.user.fp.len();
                let i = (m & 7) as usize;
                if m < 0xc0 || i == 0 || i >= n {
                    return Err(Error::Opcode(op));
                }
                let x = self.user.fp[n - 1 - i];
                let y = self.user.fp[n - 1];
                let result = match m >> 3 & 7 {
                    0 => x + y,
                    1 => x * y,
                    4 => y - x,
                    5 => x - y,
                    6 => y / x,
                    7 => x / y,
                    _ => return Err(Error::Opcode(op)),
                };
                if !result.is_finite() {
                    self.user.fpu_status |= 4;
                }
                self.user.fp[n - 1 - i] = result;
                self.user.fp.pop();
            }
            0xdc => {
                let m = self.byte()?;
                let Mem(s, o) = self.operand(m, over)? else {
                    return Err(Error::Opcode(op));
                };
                let bytes = self
                    .seg(s)?
                    .bytes
                    .get(o as usize..o as usize + 8)
                    .ok_or(Error::Address)?;
                let y = f64::from_le_bytes(bytes.try_into().map_err(|_| Error::Address)?);
                let v = self.user.fp.last_mut().ok_or(Error::Opcode(op))?;
                let x = *v;
                match m >> 3 & 7 {
                    0 => *v = x + y,
                    1 => *v = x * y,
                    4 => *v = x - y,
                    5 => *v = y - x,
                    6 => *v = x / y,
                    7 => *v = y / x,
                    k => {
                        self.user.fpu_status = (self.user.fpu_status & !0x4500)
                            | if x.is_nan() || y.is_nan() {
                                0x4500
                            } else if x == y {
                                0x4000
                            } else if x < y {
                                0x100
                            } else {
                                0
                            };
                        if k == 3 {
                            self.user.fp.pop();
                        }
                    }
                }
            }
            0xdd => {
                let m = self.byte()?;
                let operand = self.operand(m, over)?;
                match (m >> 3 & 7, operand) {
                    (kind @ (2 | 3), Reg(i)) => {
                        let n = self.user.fp.len();
                        if i >= n {
                            return Err(Error::Opcode(op));
                        }
                        self.user.fp[n - 1 - i] = self.user.fp[n - 1];
                        if kind == 3 {
                            self.user.fp.pop();
                        }
                    }
                    (k @ (4 | 5), Reg(i)) => {
                        let n = self.user.fp.len();
                        if i >= n {
                            return Err(Error::Opcode(op));
                        }
                        let x = self.user.fp[n - 1];
                        let y = self.user.fp[n - 1 - i];
                        self.user.fpu_status = (self.user.fpu_status & !0x4500)
                            | if x.is_nan() || y.is_nan() {
                                0x4500
                            } else if x == y {
                                0x4000
                            } else if x < y {
                                0x100
                            } else {
                                0
                            };
                        if k == 5 {
                            self.user.fp.pop();
                        }
                    }
                    (0, Mem(s, o)) => {
                        let bytes = self
                            .seg(s)?
                            .bytes
                            .get(o as usize..o as usize + 8)
                            .ok_or(Error::Address)?;
                        let x = f64::from_le_bytes(bytes.try_into().map_err(|_| Error::Address)?);
                        if self.user.fp.len() >= 8 {
                            return Err(Error::Limit);
                        }
                        self.user.fp.push(x);
                    }
                    (kind @ (2 | 3), Mem(s, o)) => {
                        let v = *self.user.fp.last().ok_or(Error::Opcode(op))?;
                        self.buffer((s, o), 8)?.copy_from_slice(&v.to_le_bytes());
                        if kind == 3 {
                            self.user.fp.pop();
                        }
                    }
                    (7, Mem(..)) => self.put(operand, true, self.user.fpu_status)?,
                    _ => return Err(Error::Opcode(op)),
                }
            }
            op @ (0xdf | 0xdb)
                if self
                    .seg(self.image.cs)?
                    .bytes
                    .get(self.image.ip as usize)
                    .is_some_and(|b| *b < 192) =>
            {
                let m = self.byte()?;
                let Mem(s, o) = self.operand(m, over)? else {
                    return Err(Error::Opcode(op));
                };
                let n = if op == 0xdf { 2 } else { 4 };
                if op == 0xdb && m >> 3 & 7 == 5 {
                    let bytes = self
                        .seg(s)?
                        .bytes
                        .get(o as usize..o as usize + 10)
                        .ok_or(Error::Address)?;
                    if self.user.fp.len() >= 8 {
                        return Err(Error::Limit);
                    }
                    self.user.fp.push(extended(bytes));
                    return Ok(());
                }
                if op == 0xdb && m >> 3 & 7 == 7 {
                    let v = self.user.fp.pop().ok_or(Error::Opcode(op))?;
                    self.buffer((s, o), 10)?.copy_from_slice(&store_extended(v));
                    return Ok(());
                }
                if op == 0xdf && m >> 3 & 7 == 7 {
                    let v = self.user.fp.pop().ok_or(Error::Opcode(op))? as i64;
                    self.buffer((s, o), 8)?.copy_from_slice(&v.to_le_bytes());
                    return Ok(());
                }
                if op == 0xdf && m >> 3 & 7 == 5 {
                    let bytes = self
                        .seg(s)?
                        .bytes
                        .get(o as usize..o as usize + 8)
                        .ok_or(Error::Address)?;
                    let v = i64::from_le_bytes(bytes.try_into().map_err(|_| Error::Address)?);
                    if self.user.fp.len() >= 8 {
                        return Err(Error::Limit);
                    }
                    self.user.fp.push(v as f64);
                    return Ok(());
                }
                match m >> 3 & 7 {
                    0 => {
                        let v = if n == 2 {
                            self.read_at((s, o), 0)? as i16 as i32
                        } else {
                            self.read_at((s, o), 0)? as i32
                                | ((self.read_at((s, o), 2)? as i32) << 16)
                        };
                        if self.user.fp.len() >= 8 {
                            return Err(Error::Limit);
                        }
                        self.user.fp.push(v as f64);
                    }
                    k @ (2 | 3) => {
                        let v = *self.user.fp.last().ok_or(Error::Opcode(op))? as i32;
                        self.buffer((s, o), n)?
                            .copy_from_slice(&v.to_le_bytes()[..n]);
                        if k == 3 {
                            self.user.fp.pop();
                        }
                    }
                    _ => return Err(Error::Opcode(op)),
                }
            }
            0xdf if self.seg(self.image.cs)?.bytes.get(self.image.ip as usize) == Some(&0xe0) => {
                self.byte()?;
                self.reg[0] = self.user.fpu_status;
            }
            0xd9 => {
                let m = self.byte()?;
                if (0xc0..=0xc7).contains(&m) {
                    let n = self.user.fp.len();
                    if n >= 8 || n <= m as usize % 8 {
                        return Err(Error::Opcode(op));
                    }
                    self.user.fp.push(self.user.fp[n - 1 - m as usize % 8]);
                    return Ok(());
                }
                if (0xc8..=0xcf).contains(&m) {
                    let n = self.user.fp.len();
                    let i = m as usize % 8;
                    if i >= n {
                        return Err(Error::Opcode(op));
                    }
                    self.user.fp.swap(n - 1, n - 1 - i);
                    return Ok(());
                }
                if m == 0xfa {
                    let x = self.user.fp.last_mut().ok_or(Error::Opcode(op))?;
                    if *x < 0.0 {
                        *x = f64::NAN
                    } else if *x > 0.0 && x.is_finite() {
                        let mut root = f64::from_bits((x.to_bits() >> 1) + 0x1ff8000000000000);
                        for _ in 0..7 {
                            root = (root + *x / root) * 0.5
                        }
                        *x = root;
                    }
                    return Ok(());
                }
                if m == 0xf2 {
                    if self.user.fp.len() >= 8 {
                        return Err(Error::Limit);
                    }
                    let top = self.user.fp.last_mut().ok_or(Error::Opcode(op))?;
                    if top.abs() > 1e12 {
                        self.user.fpu_status |= 0x400;
                        return Ok(());
                    }
                    let pi = core::f64::consts::PI;
                    let x = *top
                        - ((*top / pi + if *top < 0.0 { -0.5 } else { 0.5 }) as i64 as f64) * pi;
                    let (mut sin, mut cos) = (x, 1.0);
                    let (mut s, mut c) = (x, 1.0);
                    for k in 1..=12 {
                        let n = (2 * k) as f64;
                        s *= -x * x / (n * (n + 1.0));
                        c *= -x * x / (n * (n - 1.0));
                        sin += s;
                        cos += c
                    }
                    *top = sin / cos;
                    self.user.fp.push(1.0);
                    self.user.fpu_status &= !0x400;
                    return Ok(());
                }
                if m == 0xf8 {
                    let n = self.user.fp.len();
                    if n < 2 {
                        return Err(Error::Opcode(op));
                    }
                    let (x, y) = (self.user.fp[n - 1], self.user.fp[n - 2]);
                    if y == 0.0 || !x.is_finite() || !y.is_finite() {
                        return Err(Error::Divide);
                    }
                    let q = (x / y) as i64;
                    self.user.fp[n - 1] = x - y * q as f64;
                    self.user.fpu_status = (self.user.fpu_status & !0x4700)
                        | (((q as u16) & 4) << 6)
                        | (((q as u16) & 2) << 13)
                        | (((q as u16) & 1) << 9);
                    return Ok(());
                }
                if m == 0xf1 {
                    let x = self.user.fp.pop().ok_or(Error::Opcode(op))?;
                    let y = self.user.fp.last_mut().ok_or(Error::Opcode(op))?;
                    *y *= log2(x);
                    return Ok(());
                }
                if m == 0xe4 {
                    let x = *self.user.fp.last().ok_or(Error::Opcode(op))?;
                    self.user.fpu_status = (self.user.fpu_status & !0x4500)
                        | if x.is_nan() {
                            0x4500
                        } else if x == 0. {
                            0x4000
                        } else if x < 0. {
                            0x100
                        } else {
                            0
                        };
                    return Ok(());
                }
                if m == 0xf0 {
                    let v = self.user.fp.last_mut().ok_or(Error::Opcode(op))?;
                    if v.abs() > 1. {
                        return Err(Error::Opcode(op));
                    }
                    let x = *v * core::f64::consts::LN_2;
                    let mut term = x;
                    let mut sum = x;
                    for n in 2..=18 {
                        term *= x / n as f64;
                        sum += term;
                    }
                    *v = sum;
                    return Ok(());
                }
                if m == 0xfd {
                    let n = self.user.fp.len();
                    if n < 2 {
                        return Err(Error::Opcode(op));
                    }
                    let mut exp = (self.user.fp[n - 2] as i32).clamp(-2200, 2200);
                    while exp != 0 {
                        let step = exp.clamp(-1022, 1023);
                        self.user.fp[n - 1] *= f64::from_bits(((step + 1023) as u64) << 52);
                        exp -= step;
                    }
                    return Ok(());
                }
                if m == 0xe5 {
                    let status = match self.user.fp.last() {
                        None => 0x4100,
                        Some(v) => {
                            (if v.is_sign_negative() { 0x200 } else { 0 })
                                | match v.classify() {
                                    core::num::FpCategory::Nan => 0x100,
                                    core::num::FpCategory::Infinite => 0x500,
                                    core::num::FpCategory::Normal => 0x400,
                                    core::num::FpCategory::Subnormal => 0x4400,
                                    core::num::FpCategory::Zero => 0x4000,
                                }
                        }
                    };
                    self.user.fpu_status = (self.user.fpu_status & !0x4700) | status;
                    return Ok(());
                }
                if m == 0xfc {
                    let x = self.user.fp.last_mut().ok_or(Error::Opcode(op))?;
                    if x.abs() < 4503599627370496.0 {
                        let trunc = *x as i64 as f64;
                        let frac = *x - trunc;
                        *x = match self.user.fpu_control >> 10 & 3 {
                            0 if frac.abs() > 0.5
                                || frac.abs() == 0.5 && (trunc as i64) & 1 != 0 =>
                            {
                                trunc + if frac < 0. { -1. } else { 1. }
                            }
                            1 if frac < 0. => trunc - 1.,
                            2 if frac > 0. => trunc + 1.,
                            _ => trunc,
                        };
                    }
                    return Ok(());
                }
                if m == 0xe1 {
                    let x = self.user.fp.last_mut().ok_or(Error::Opcode(op))?;
                    *x = x.abs();
                    return Ok(());
                }
                if m == 0xe0 {
                    let v = self.user.fp.last_mut().ok_or(Error::Opcode(op))?;
                    *v = -*v;
                    return Ok(());
                }
                if matches!(m, 0xe8..=0xee) {
                    if self.user.fp.len() >= 8 {
                        return Err(Error::Limit);
                    }
                    self.user.fp.push(
                        [
                            1.,
                            core::f64::consts::LOG2_10,
                            core::f64::consts::LOG2_E,
                            core::f64::consts::PI,
                            core::f64::consts::LOG10_2,
                            core::f64::consts::LN_2,
                            0.,
                        ][(m - 0xe8) as usize],
                    );
                    return Ok(());
                }
                let operand = self.operand(m, over)?;
                match (m >> 3 & 7, operand) {
                    (0, Mem(s, o)) => {
                        if self.user.fp.len() >= 8 {
                            return Err(Error::Limit);
                        }
                        let bits = self.read_at((s, o), 0)? as u32
                            | ((self.read_at((s, o), 2)? as u32) << 16);
                        self.user.fp.push(f32::from_bits(bits) as f64);
                    }
                    (7, Mem(..)) => self.put(operand, true, self.user.fpu_control)?,
                    (5, Mem(..)) => self.user.fpu_control = self.get(operand, true)?,
                    _ => return Err(Error::Opcode(op)),
                }
            }
            _ => return Err(Error::Opcode(op)),
        }
        Ok(())
    }
}

#[test]
fn binary64_extended_round_trip() {
    for v in [
        0.,
        -0.,
        1.,
        -42.25,
        f64::MAX,
        f64::MIN_POSITIVE,
        f64::from_bits(1),
        f64::INFINITY,
    ] {
        assert_eq!(extended(&store_extended(v)).to_bits(), v.to_bits());
    }
    assert!(extended(&store_extended(f64::NAN)).is_nan());
    assert_eq!(log2(2.), 1.);
}
