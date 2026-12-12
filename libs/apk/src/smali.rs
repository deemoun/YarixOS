//! Read-only Dalvik disassembly. Addresses are measured in 16-bit code units.
use super::*;
use crate::opcodes::NAMES;
use alloc::collections::BTreeSet;

#[derive(Default)]
pub struct Smali {
    pub lines: Vec<String>,
    pub classes: BTreeMap<String, core::ops::Range<usize>>,
    bytes: usize,
}
impl Smali {
    pub fn is_truncated(&self) -> bool {
        self.bytes > 12 << 20
    }

    fn line(&mut self, s: String) -> Result<()> {
        self.bytes += s.len() + 32;
        if self.is_truncated() {
            return Err("Smali listing exceeds 12 MiB limit".into());
        }
        self.lines.push(s);
        Ok(())
    }
}
struct Dex<'a>(&'a [u8]);
impl Dex<'_> {
    fn u16(&self, i: usize) -> Result<usize> {
        Ok(u16::from_le_bytes(
            self.0
                .get(i..i + 2)
                .ok_or("truncated DEX word")?
                .try_into()
                .unwrap(),
        ) as usize)
    }
    fn u32(&self, i: usize) -> Result<usize> {
        Ok(u32::from_le_bytes(
            self.0
                .get(i..i + 4)
                .ok_or("truncated DEX index")?
                .try_into()
                .unwrap(),
        ) as usize)
    }
    fn item(&self, header: usize, index: usize, stride: usize) -> Result<usize> {
        if index >= self.u32(header)? {
            return Err("DEX table index out of range".into());
        }
        Ok(self.u32(header + 4)? + index * stride)
    }
    fn leb(&self, pos: &mut usize) -> Result<usize> {
        let mut n = 0;
        for shift in (0..35).step_by(7) {
            let v = *self.0.get(*pos).ok_or("truncated ULEB128")?;
            *pos += 1;
            if shift == 28 && v > 15 {
                break;
            }
            n |= ((v & 127) as usize) << shift;
            if v < 128 {
                return Ok(n);
            }
        }
        Err("invalid ULEB128".into())
    }
    fn string(&self, id: usize) -> Result<String> {
        let mut p = self.u32(self.item(56, id, 4)?)?;
        let len = self.leb(&mut p)?;
        if len > 65536 {
            return Err("string exceeds listing limit".into());
        }
        let mut s = String::new();
        for _ in 0..len {
            let b = *self.0.get(p).ok_or("truncated string")?;
            p += 1;
            let unit = match b {
                1..=127 => b as u16,
                192..=239 => {
                    let mut n = (b & if b < 224 { 31 } else { 15 }) as u16;
                    for _ in 0..if b < 224 { 1 } else { 2 } {
                        let c = *self.0.get(p).ok_or("truncated string")?;
                        p += 1;
                        if c & 192 != 128 {
                            return Err("invalid MUTF-8".into());
                        }
                        n = n << 6 | (c & 63) as u16;
                    }
                    n
                }
                _ => return Err("invalid MUTF-8".into()),
            };
            match unit {
                34 => s.push_str("\\\""),
                92 => s.push_str("\\\\"),
                32..=126 => s.push(unit as u8 as char),
                _ => write!(s, "\\u{unit:04x}").unwrap(),
            }
        }
        if self.0.get(p) != Some(&0) {
            return Err("invalid string terminator".into());
        }
        Ok(s)
    }
    fn ty(&self, id: usize) -> Result<String> {
        self.string(self.u32(self.item(64, id, 4)?)?)
    }
    fn types(&self, p: usize) -> Result<Vec<String>> {
        let mut out = Vec::new();
        if p != 0 {
            let n = self.u32(p)?;
            if n > 65535 {
                return Err("invalid type list".into());
            }
            let mut bytes = 0usize;
            for i in 0..n {
                let ty = self.ty(self.u16(p + 4 + i * 2)?)?;
                bytes += ty.len() + 24;
                if bytes > 256 * 1024 {
                    return Err("DEX type list exceeds rendering limit".into());
                }
                out.push(ty)
            }
        }
        Ok(out)
    }
    fn method(&self, id: usize) -> Result<(String, String, String)> {
        let m = self.item(88, id, 8)?;
        Ok((
            self.ty(self.u16(m)?)?,
            self.string(self.u32(m + 4)?)?,
            self.proto(self.u16(m + 2)?)?,
        ))
    }
    fn proto(&self, id: usize) -> Result<String> {
        let p = self.item(72, id, 12)?;
        Ok(format!(
            "({}){}",
            self.types(self.u32(p + 8)?)?.concat(),
            self.ty(self.u32(p + 4)?)?
        ))
    }
    fn field(&self, id: usize) -> Result<(String, String)> {
        let f = self.item(80, id, 8)?;
        Ok((
            self.ty(self.u16(f)?)?,
            format!(
                "{}:{}",
                self.string(self.u32(f + 4)?)?,
                self.ty(self.u16(f + 2)?)?
            ),
        ))
    }
}
fn flags(n: usize, kind: &str) -> String {
    let mut s = String::new();
    for (bit, name) in [
        (1, "public"),
        (2, "private"),
        (4, "protected"),
        (8, "static"),
        (16, "final"),
        (32, "synchronized"),
        (
            64,
            if kind == "field" {
                "volatile"
            } else {
                "bridge"
            },
        ),
        (
            128,
            if kind == "field" {
                "transient"
            } else {
                "varargs"
            },
        ),
        (256, "native"),
        (512, "interface"),
        (1024, "abstract"),
        (2048, "strictfp"),
        (4096, "synthetic"),
        (8192, "annotation"),
        (16384, "enum"),
        (65536, "constructor"),
        (131072, "declared-synchronized"),
    ] {
        if n & bit != 0 {
            s.push_str(name);
            s.push(' ');
        }
    }
    s
}
struct Ins {
    width: usize,
    text: String,
    target: Option<usize>,
    call: Option<(String, String)>,
}
fn instruction(d: &Dex, base: usize, pc: usize, n: usize) -> Result<Ins> {
    let w = |k: usize| {
        if pc + k >= n {
            Err("truncated instruction".into())
        } else {
            d.u16(base + 2 * (pc + k))
        }
    };
    let first = w(0)?;
    let op = first & 255;
    let a = first >> 8;
    let x = a & 15;
    let y = a >> 4;
    let mut target = None;
    let mut call = None;
    let mut branch = |delta: i32| -> Result<String> {
        let t = pc as i64 + delta as i64;
        if t < 0 || t >= n as i64 {
            return Err("invalid branch target".into());
        }
        target = Some(t as usize);
        Ok(format!(":L{t:04x}"))
    };
    let wide = || -> Result<i32> { Ok((w(1)? | w(2)? << 16) as i32) };
    let (width, args) = match op {
        0 if a != 0 => return Err("switch or array payload".into()),
        0 | 0x0e => (1, String::new()),
        1 | 4 | 7 | 0x21 | 0x7b..=0x8f | 0xb0..=0xcf => (1, format!("v{x}, v{y}")),
        2 | 5 | 8 => (2, format!("v{a}, v{}", w(1)?)),
        3 | 6 | 9 => (3, format!("v{}, v{}", w(1)?, w(2)?)),
        0xa..=0xd | 0xf..=0x11 | 0x1d | 0x1e | 0x27 => (1, format!("v{a}")),
        0x12 => (1, format!("v{x}, {}", (y as i8) << 4 >> 4)),
        0x13 | 0x16 => (2, format!("v{a}, {}", w(1)? as i16)),
        0x14 | 0x17 => (3, format!("v{a}, {}", wide()?)),
        0x15 => (2, format!("v{a}, {}", (w(1)? << 16) as i32)),
        0x19 => (2, format!("v{a}, {}L", (w(1)? as i64) << 48)),
        0x18 => {
            let v =
                w(1)? as u64 | (w(2)? as u64) << 16 | (w(3)? as u64) << 32 | (w(4)? as u64) << 48;
            (5, format!("v{a}, {}L", v as i64))
        }
        0x1a | 0x1b => {
            let id = if op == 0x1a {
                w(1)?
            } else {
                wide()? as u32 as usize
            };
            (
                if op == 0x1a { 2 } else { 3 },
                format!("v{a}, \"{}\"", d.string(id)?),
            )
        }
        0x1c | 0x1f | 0x22 => (2, format!("v{a}, {}", d.ty(w(1)?)?)),
        0x20 | 0x23 => (2, format!("v{x}, v{y}, {}", d.ty(w(1)?)?)),
        0x26 | 0x2b | 0x2c => (3, format!("v{a}, {}", branch(wide()?)?)),
        0x28 => (1, branch(a as i8 as i32)?),
        0x29 => (2, branch(w(1)? as i16 as i32)?),
        0x2a => (3, branch(wide()?)?),
        0x32..=0x37 => (2, format!("v{x}, v{y}, {}", branch(w(1)? as i16 as i32)?)),
        0x38..=0x3d => (2, format!("v{a}, {}", branch(w(1)? as i16 as i32)?)),
        0x2d..=0x31 | 0x44..=0x51 | 0x90..=0xaf => {
            (2, format!("v{a}, v{}, v{}", w(1)? & 255, w(1)? >> 8))
        }
        0x52..=0x6d => {
            let (owner, field) = d.field(w(1)?)?;
            let regs = if op < 0x60 {
                format!("v{x}, v{y}")
            } else {
                format!("v{a}")
            };
            (2, format!("{regs}, {owner}->{field}"))
        }
        0x24 | 0x25 | 0x6e..=0x72 | 0x74..=0x78 | 0xfa | 0xfb => {
            let range = matches!(op, 0x25 | 0x74..=0x78 | 0xfb);
            let rr = w(2)?;
            let regs = if range {
                if a == 0 {
                    String::new()
                } else {
                    format!("v{rr} .. v{}", rr + a - 1)
                }
            } else {
                if y > 5 {
                    return Err("invalid invoke registers".into());
                }
                let reg = [rr & 15, (rr >> 4) & 15, (rr >> 8) & 15, rr >> 12, x];
                reg[..y]
                    .iter()
                    .map(|r| format!("v{r}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let sym = if op <= 0x25 {
                d.ty(w(1)?)?
            } else {
                let (c, m, p) = d.method(w(1)?)?;
                let sym = format!("{c}->{m}{p}");
                call = Some((c, m));
                sym
            };
            if op >= 0xfa {
                (4, format!("{{{regs}}}, {sym}, {}", d.proto(w(3)?)?))
            } else {
                (3, format!("{{{regs}}}, {sym}"))
            }
        }
        0xff => (2, format!("v{a}, {}", d.proto(w(1)?)?)),
        0xd0..=0xd7 => (2, format!("v{x}, v{y}, {}", w(1)? as i16)),
        0xd8..=0xe2 => (2, format!("v{a}, v{}, {}", w(1)? & 255, (w(1)? >> 8) as i8)),
        _ => return Err(format!("unsupported opcode 0x{op:02x}")),
    };
    let name = NAMES[op];
    if name.is_empty() {
        return Err(format!("unknown opcode {op:02x}"));
    }
    Ok(Ins {
        width,
        text: format!("    {name} {args}").trim_end().into(),
        target,
        call,
    })
}

fn payload(
    d: &Dex,
    base: usize,
    pc: usize,
    n: usize,
    refs: &BTreeMap<usize, (usize, usize)>,
    labels: &mut BTreeSet<usize>,
) -> Result<Ins> {
    let w = |k| {
        if pc + k < n {
            d.u16(base + 2 * (pc + k))
        } else {
            Err("truncated payload".into())
        }
    };
    let i32at = |k| -> Result<i32> { Ok((w(k)? | w(k + 1)? << 16) as i32) };
    let kind = w(0)?;
    let count = w(1)?;
    let mut text = String::new();
    let width = match kind {
        0x100 | 0x200 => {
            let &(origin, op) = refs.get(&pc).ok_or("unresolved switch payload")?;
            if (kind == 0x100) != (op == 0x2b) || !matches!(op, 0x2b | 0x2c) {
                return Err("switch payload kind mismatch".into());
            }
            let packed = kind == 0x100;
            if packed {
                write!(text, "    .packed-switch {}", i32at(2)?).unwrap();
            } else {
                text.push_str("    .sparse-switch");
            }
            for k in 0..count {
                let offset = i32at(if packed {
                    4 + 2 * k
                } else {
                    2 + 2 * count + 2 * k
                })?;
                let t = origin as i64 + offset as i64;
                if t < 0 || t >= n as i64 {
                    return Err("invalid switch target".into());
                }
                labels.insert(t as usize);
                if packed {
                    write!(text, "\n        :L{t:04x}").unwrap()
                } else {
                    write!(text, "\n        {} -> :L{t:04x}", i32at(2 + k * 2)?).unwrap()
                }
            }
            text.push_str(if packed {
                "\n    .end packed-switch"
            } else {
                "\n    .end sparse-switch"
            });
            if packed { 4 + 2 * count } else { 2 + 4 * count }
        }
        0x300 => {
            if !matches!(count, 1 | 2 | 4 | 8) {
                return Err("invalid array element width".into());
            }
            let items = i32at(2)? as u32 as usize;
            if items > 65536 {
                return Err("array payload exceeds listing limit".into());
            }
            let bytes = items * count;
            let width = 4 + bytes.div_ceil(2);
            if pc + width > n {
                return Err("truncated array payload".into());
            }
            write!(text, "    .array-data {count}").unwrap();
            for k in 0..items {
                let off = base + 2 * (pc + 4) + k * count;
                let mut v = 0u64;
                for (j, b) in
                    d.0.get(off..off + count)
                        .ok_or("truncated array")?
                        .iter()
                        .enumerate()
                {
                    v |= (*b as u64) << (j * 8)
                }
                write!(text, "\n        0x{v:x}").unwrap();
            }
            text.push_str("\n    .end array-data");
            width
        }
        _ => return Err("unknown payload".into()),
    };
    Ok(Ins {
        width,
        text,
        target: None,
        call: None,
    })
}

fn catches(d: &Dex, code: usize, n: usize, labels: &mut BTreeSet<usize>) -> Result<Vec<String>> {
    let count = d.u16(code + 6)?;
    let mut out = Vec::new();
    if count == 0 {
        return Ok(out);
    }
    let table = code + 16 + 2 * (n + n % 2);
    let handlers = table + count * 8;
    for i in 0..count {
        let item = table + i * 8;
        let start = d.u32(item)?;
        let end = start + d.u16(item + 4)?;
        if start >= end || end > n {
            return Err("invalid try range".into());
        }
        labels.extend([start, end]);
        let mut pos = handlers + d.u16(item + 6)?;
        let mut size = 0i64;
        for shift in (0..35).step_by(7) {
            let b = *d.0.get(pos).ok_or("truncated handler count")?;
            pos += 1;
            size |= ((b & 127) as i64) << shift;
            if b & 128 == 0 {
                if b & 64 != 0 {
                    size |= (-1i64) << (shift + 7);
                }
                break;
            }
            if shift == 28 {
                return Err("invalid handler count".into());
            }
        }
        if size.unsigned_abs() > 65535 {
            return Err("invalid handler count".into());
        }
        for j in 0..size.unsigned_abs() + u64::from(size <= 0) {
            let kind = if j == size.unsigned_abs() {
                ".catchall".into()
            } else {
                format!(".catch {}", d.ty(d.leb(&mut pos)?)?)
            };
            let target = d.leb(&mut pos)?;
            if target >= n || out.len() >= 65536 {
                return Err("invalid exception handler".into());
            }
            labels.insert(target);
            out.push(format!(
                "    {kind} {{:L{start:04x} .. :L{end:04x}}} :L{target:04x}"
            ));
        }
    }
    Ok(out)
}

pub(super) fn render(
    path: &str,
    b: &[u8],
    rules: &Rules,
    listing: &mut Smali,
    hits: &mut Vec<yarixos_json::Value>,
    notes: &mut Vec<String>,
) -> Result<()> {
    render_methods(path, b, Some(rules), listing, hits, notes, None)?;
    Ok(())
}

/// A decoded caller and the zero-based line containing its invoke instruction.
pub struct CallSite {
    pub caller: String,
    pub lines: Vec<String>,
    pub line: usize,
}

struct Lookup<'a> {
    evidence: &'a str,
    caller: Option<&'a str>,
    offset: Option<usize>,
    ids: BTreeSet<usize>,
}

impl Lookup<'_> {
    fn candidate(&self, d: &Dex, code: usize) -> Result<bool> {
        if code == 0 {
            return Ok(false);
        }
        let size = d.u32(code + 12)?;
        let bytes =
            d.0.get(code + 16..code + 16 + size * 2)
                .ok_or("truncated code item")?;
        Ok(bytes
            .chunks_exact(2)
            .zip(bytes.chunks_exact(2).skip(1))
            .any(|(op, arg)| {
                matches!(op[0], 0x6e..=0x72 | 0x74..=0x78 | 0xfa | 0xfb)
                    && self
                        .ids
                        .contains(&(u16::from_le_bytes([arg[0], arg[1]]) as usize))
            }))
    }
}

/// Resolve an API reference against actual decoded instructions, including overloads.
pub fn find_call_site(
    path: &str,
    bytes: &[u8],
    evidence: &str,
    caller: Option<&str>,
    offset: Option<usize>,
) -> Result<Option<CallSite>> {
    let d = Dex(bytes);
    let (owner, name) = evidence
        .split_once("->")
        .ok_or("Invalid method reference")?;
    let mut ids = BTreeSet::new();
    for id in 0..d.u32(88)? {
        let at = d.item(88, id, 8)?;
        if d.string(d.u32(at + 4)?)? == name && d.ty(d.u16(at)?)? == owner {
            ids.insert(id);
        }
    }
    let lookup = Lookup {
        evidence,
        caller,
        offset,
        ids,
    };
    render_methods(
        path,
        bytes,
        None,
        &mut Smali::default(),
        &mut Vec::new(),
        &mut Vec::new(),
        Some(&lookup),
    )
}

fn render_methods(
    path: &str,
    b: &[u8],
    rules: Option<&Rules>,
    listing: &mut Smali,
    hits: &mut Vec<yarixos_json::Value>,
    notes: &mut Vec<String>,
    lookup: Option<&Lookup<'_>>,
) -> Result<Option<CallSite>> {
    let d = Dex(b);
    let count = d.u32(96)?;
    for index in 0..count {
        let c = d.item(96, index, 32)?;
        let owner = d.ty(d.u32(c)?)?;
        let begin = listing.lines.len();
        if lookup.is_none() {
            if listing.classes.contains_key(&format!("{path} {owner}")) {
                return Err("Duplicate class definition".into());
            }
            listing.line(format!(".class {}{owner}", flags(d.u32(c + 4)?, "class")))?;
            if d.u32(c + 8)? != u32::MAX as usize {
                listing.line(format!(".super {}", d.ty(d.u32(c + 8)?)?))?;
            }
            for ty in d.types(d.u32(c + 12)?)? {
                listing.line(format!(".implements {ty}"))?;
            }
        }
        let mut pos = d.u32(c + 24)?;
        if pos != 0 {
            let sizes = [
                d.leb(&mut pos)?,
                d.leb(&mut pos)?,
                d.leb(&mut pos)?,
                d.leb(&mut pos)?,
            ];
            for (group, size) in sizes.into_iter().enumerate() {
                let mut id = 0;
                for _ in 0..size {
                    id += d.leb(&mut pos)?;
                    let access = d.leb(&mut pos)?;
                    if group < 2 {
                        if lookup.is_some() {
                            continue;
                        }
                        listing.line(format!(
                            ".field {}{}",
                            flags(access, "field"),
                            d.field(id)?.1
                        ))?;
                        continue;
                    }
                    let code = d.leb(&mut pos)?;
                    if let Some(query) = lookup
                        && !query.candidate(&d, code)?
                    {
                        continue;
                    }
                    let (_, name, proto) = d.method(id)?;
                    let caller = format!("{owner}->{name}{proto}");
                    let mut matched = None;
                    if let Some(query) = lookup {
                        if query.caller.is_some_and(|c| c != caller) {
                            continue;
                        }
                        *listing = Smali::default();
                    }
                    listing.line(format!(".method {}{name}{proto}", flags(access, "method")))?;
                    if code != 0 {
                        listing.line(format!("    .registers {}", d.u16(code)?))?;
                        let n = d.u32(code + 12)?;
                        let base = code + 16;
                        let mut pc = 0;
                        let mut labels = BTreeSet::new();
                        let mut refs = BTreeMap::new();
                        let mut decoded = Vec::new();
                        let mut text_bytes = 0usize;
                        while pc < n {
                            if decoded.len() > 65536 {
                                return Err("method listing exceeds instruction limit".into());
                            }
                            let opcode = d.u16(base + pc * 2)?;
                            let item = if opcode & 255 == 0 && opcode != 0 {
                                payload(&d, base, pc, n, &refs, &mut labels)
                            } else {
                                instruction(&d, base, pc, n)
                            };
                            match item {
                                Ok(ins) => {
                                    text_bytes += ins.text.len();
                                    if text_bytes > 8 << 20 {
                                        return Err("method text exceeds listing limit".into());
                                    }
                                    if let Some(t) = ins.target {
                                        labels.insert(t);
                                        if matches!(opcode & 255, 0x26 | 0x2b | 0x2c) {
                                            refs.insert(t, (pc, opcode & 255));
                                        }
                                    }
                                    let width = ins.width;
                                    decoded.push((pc, ins));
                                    pc += width;
                                }
                                Err(e) => {
                                    let msg = format!("{path} {caller} +0x{pc:x}: {e}");
                                    if lookup.is_none() {
                                        notes.push(msg.clone());
                                    }
                                    listing.line(format!("    # Partial method: {msg}"))?;
                                    break;
                                }
                            }
                        }
                        let exceptions = catches(&d, code, n, &mut labels)?;
                        for (offset, ins) in decoded {
                            if labels.contains(&offset) {
                                listing.line(format!("    :L{offset:04x}"))?;
                            }
                            let line = listing.lines.len();
                            for text in ins.text.lines() {
                                listing.line(text.into())?;
                            }
                            if let Some((class, method)) = ins.call {
                                if let Some(query) = lookup {
                                    if matched.is_none()
                                        && query.offset.is_none_or(|pc| pc == offset)
                                        && query.evidence.split_once("->")
                                            == Some((class.as_str(), method.as_str()))
                                    {
                                        matched = Some(line);
                                    }
                                } else if let Some(rules) = rules {
                                    rules
                                        .call(path, &class, &method, &caller, offset, line, hits)?;
                                }
                            }
                        }
                        if labels.contains(&n) {
                            listing.line(format!("    :L{n:04x}"))?;
                        }
                        for catch in exceptions {
                            listing.line(catch)?;
                        }
                    }
                    listing.line(".end method".into())?;
                    if let Some(line) = matched {
                        return Ok(Some(CallSite {
                            caller,
                            lines: core::mem::take(&mut listing.lines),
                            line,
                        }));
                    }
                }
            }
        }
        if lookup.is_some() {
            continue;
        }
        listing
            .classes
            .insert(format!("{path} {owner}"), begin..listing.lines.len());
    }
    Ok(None)
}
