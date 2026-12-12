//! A bounded interpreter for zero-argument _BST methods. No AML can issue
//! port writes. EC operands yield until a read completes on the SCI.
use super::{integer, package};

#[derive(Clone, Copy, Default)]
struct Field {
    name: [u8; 4],
    offset: u8,
    width: u8,
}

#[derive(Clone, Copy)]
pub(super) struct Program {
    scalar: bool,
    code: [u8; 256],
    len: usize,
    name: [u8; 4],
    initial: [u32; 4],
    fields: [Field; 16],
}
pub(super) enum Result {
    Done([u32; 4]),
    Read(u8),
}

fn length(b: &mut &[u8]) -> Option<usize> {
    let first = *b.first()?;
    let n = (first >> 6) as usize;
    let mut len = (first & if n == 0 { 63 } else { 15 }) as usize;
    for i in 0..n {
        len |= (*b.get(1 + i)? as usize) << (4 + 8 * i)
    }
    *b = &b[1 + n..];
    Some(len)
}

// Accept only byte-access, unlocked EC fields in the battery's local namespace.
pub(super) fn region(b: &[u8]) -> Option<&[u8]> {
    let (_, b) = integer(b.get(5..)?)?;
    Some(integer(b)?.1)
}
impl Program {
    pub(super) fn compile(body: &[u8]) -> Option<Self> {
        Self::parse(body, false)
    }
    pub(super) fn parse(body: &[u8], scalar: bool) -> Option<Self> {
        let mut b = body;
        let mut ec = None;
        let mut fields = [Field::default(); 16];
        let mut count = 0;
        let mut method = None;
        while let Some((&op, rest)) = b.split_first() {
            b = rest;
            match op {
                8 => {
                    b = b.get(4..)?;
                    if let Some((_, tail)) = integer(b) {
                        b = tail
                    } else if b.first() == Some(&13) {
                        b = &b[b.iter().position(|v| *v == 0)? + 1..]
                    } else if !matches!(b.first(), Some(0x11..=0x13)) {
                        return None;
                    }
                }
                0x10..=0x14 => {
                    let (obj, tail) = package(b)?;
                    b = tail;
                    if op == 0x14
                        && obj.starts_with(if scalar { b"_LID" } else { b"_BST" })
                        && obj.get(4)? & 7 == 0
                    {
                        method = Some(&obj[5..])
                    }
                }
                0x5b if b.first() == Some(&0x80) => {
                    let name = b.get(1..5)?;
                    if *b.get(5)? != 3 {
                        return None;
                    }
                    let (base, r) = integer(b.get(6..)?)?;
                    let (size, r) = integer(r)?;
                    if base.checked_add(size)? > 256 {
                        return None;
                    }
                    ec = Some((name, base as usize, size as usize));
                    b = r
                }
                0x5b if b.first() == Some(&0x81) => {
                    let (mut f, tail) = package(&b[1..])?;
                    b = tail;
                    let (name, base, size) = ec?;
                    if f.get(..4)? != name || *f.get(4)? & 31 > 1 {
                        return None;
                    }
                    f = &f[5..];
                    let mut bit = 0usize;
                    while !f.is_empty() {
                        let id = if f[0] == 0 {
                            f = &f[1..];
                            None
                        } else {
                            let id = f.get(..4)?.try_into().ok()?;
                            f = &f[4..];
                            Some(id)
                        };
                        let width = length(&mut f)?;
                        if bit + width > size * 8 {
                            return None;
                        }
                        if let Some(name) = id {
                            if !matches!(width, 8 | 16 | 32) || bit % 8 != 0 {
                                return None;
                            }
                            *fields.get_mut(count)? = Field {
                                name,
                                offset: (base + bit / 8) as u8,
                                width: (width / 8) as u8,
                            };
                            count += 1;
                        }
                        bit += width;
                    }
                }
                0xa3 => {}
                _ => return None,
            }
        }
        let code = method?;
        let name = if scalar {
            [0; 4]
        } else {
            code.get(code.len().checked_sub(5)?..)?
                .strip_prefix(&[0xa4])?
                .try_into()
                .ok()?
        };
        // scalar methods return an integer rather than a package.
        let initial = if scalar {
            [0; 4]
        } else {
            super::numbers(body, &name)?
        };
        let mut p = Self {
            scalar,
            code: [0; 256],
            len: code.len(),
            name,
            initial,
            fields,
        };
        p.code.get_mut(..code.len())?.copy_from_slice(code);
        if !scalar
            && !code.starts_with(&[0x70])
            && !matches!(
                code.first(),
                Some(0x72 | 0x74 | 0x77 | 0x79..=0x7b | 0x7d | 0x7f)
            )
        {
            return None;
        }
        p.run(0, &|_| Some(0))?;
        Some(p)
    }
    pub(super) fn run(&self, ticks: u64, read: &dyn Fn(u8) -> Option<u8>) -> Option<Result> {
        let mut vm = Vm {
            p: self,
            code: &self.code[..self.len],
            locals: [0; 8],
            values: self.initial,
            read,
            missing: None,
            ticks,
        };
        let result = vm.execute();
        if let Some(addr) = vm.missing {
            return Some(Result::Read(addr));
        }
        result.map(Result::Done)
    }
}
struct Vm<'a> {
    p: &'a Program,
    code: &'a [u8],
    locals: [u64; 8],
    values: [u32; 4],
    read: &'a dyn Fn(u8) -> Option<u8>,
    missing: Option<u8>,
    ticks: u64,
}
impl Vm<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (&v, b) = self.code.split_first()?;
        self.code = b;
        Some(v)
    }
    fn expr(&mut self, depth: usize) -> Option<u64> {
        if depth > 12 {
            return None;
        }
        if let Some((v, tail)) = integer(self.code) {
            self.code = tail;
            return Some(v as u64);
        }
        let op = self.byte()?;
        match op {
            0x60..=0x67 => Some(self.locals[(op - 0x60) as usize]),
            0x5b if self.byte()? == 0x33 => Some(self.ticks.wrapping_mul(100000)),
            0x72 | 0x74 | 0x77 | 0x79..=0x7b | 0x7d | 0x7f => {
                let a = self.expr(depth + 1)?;
                let b = self.expr(depth + 1)?;
                let v = match op {
                    0x72 => a.wrapping_add(b),
                    0x74 => a.wrapping_sub(b),
                    0x77 => a.wrapping_mul(b),
                    0x79 => {
                        if b >= 64 {
                            0
                        } else {
                            a << b
                        }
                    }
                    0x7a => {
                        if b >= 64 {
                            0
                        } else {
                            a >> b
                        }
                    }
                    0x7b => a & b,
                    0x7d => a | b,
                    _ => a ^ b,
                };
                self.store(v)?;
                Some(v)
            }
            b'A'..=b'Z' | b'_' => {
                let id = [op, self.byte()?, self.byte()?, self.byte()?];
                let f = self.p.fields.iter().find(|f| f.name == id)?;
                let mut value = 0;
                for i in 0..f.width {
                    let addr = f.offset + i;
                    let Some(byte) = (self.read)(addr) else {
                        self.missing = Some(addr);
                        return None;
                    };
                    value |= (byte as u64) << (8 * i);
                }
                Some(value)
            }
            _ => None,
        }
    }
    fn store(&mut self, v: u64) -> Option<()> {
        match self.byte()? {
            0 => {}
            n @ 0x60..=0x67 => self.locals[(n - 0x60) as usize] = v,
            0x88 => {
                self.code = self.code.strip_prefix(&self.p.name)?;
                let (i, tail) = integer(self.code)?;
                self.code = tail.strip_prefix(&[0])?;
                *self.values.get_mut(i as usize)? = v as u32;
            }
            _ => return None,
        }
        Some(())
    }
    fn execute(&mut self) -> Option<[u32; 4]> {
        while let Some(&op) = self.code.first() {
            match op {
                0xa4 if self.p.scalar => {
                    self.byte()?;
                    let v = self.expr(0)?;
                    return self.code.is_empty().then_some([u32::from(v != 0), 0, 0, 0]);
                }
                0xa4 => return (self.code[1..] == self.p.name).then_some(self.values),
                0x70 => {
                    self.byte()?;
                    let v = self.expr(0)?;
                    self.store(v)?;
                }
                _ => {
                    self.expr(0)?;
                }
            }
        }
        None
    }
}
