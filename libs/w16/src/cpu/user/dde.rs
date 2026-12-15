//! Synchronous DDE within a single guest. Native IPC and network shares
//! are never opened by these calls.
use super::*;
use Api::*;
#[derive(Default)]
pub(super) struct Exchange {
    data: Vec<Option<Data>>,
    conversations: Vec<Option<Conversation>>,
}
struct Data {
    seg: u16,
    len: usize,
    access: u16,
}
#[derive(Clone, Copy)]
struct Conversation {
    service: u16,
    topic: u16,
    user: u32,
}
const INVALID: u16 = 0x4006;
const NO_CONV: u16 = 0x400a;
fn slot<T>(list: &mut Vec<Option<T>>, v: T) -> u16 {
    let i = list.iter().position(Option::is_none).unwrap_or(list.len());
    if i == list.len() {
        list.push(None)
    }
    list[i] = Some(v);
    i as u16 + 1
}
impl Cpu {
    pub(super) fn clear_exchange(&mut self) -> Result<()> {
        for item in core::mem::take(&mut self.user.exchange)
            .data
            .into_iter()
            .flatten()
        {
            self.free_block(item.seg)?
        }
        Ok(())
    }
    fn dde_fail(&mut self, code: u16) -> Result<u16> {
        self.user.dde_error = code;
        self.ret32(0)
    }
    fn dde_string(&self, id: u32) -> bool {
        id != 0
            && self
                .user
                .dde_strings
                .get(id as usize - 1)
                .is_some_and(|e| e.1 != 0)
    }
    fn dde_data(&mut self, src: Ptr, len: usize, off: usize) -> Result<u16> {
        if len + off > 65535 || self.user.exchange.data.iter().flatten().count() >= 32 {
            return self.dde_fail(0x4008);
        }
        let b = if src != (0, 0) && len != 0 {
            self.bytes_at(src, len)?.to_vec()
        } else {
            Vec::new()
        };
        let seg = self.guest_block((len + off).max(1))?;
        if seg == 0 {
            return self.dde_fail(0x4008);
        }
        if !b.is_empty() {
            self.buffer((seg, off as u16), len)?.copy_from_slice(&b)
        }
        Ok(slot(
            &mut self.user.exchange.data,
            Data {
                seg,
                len: off + len,
                access: 0,
            },
        ))
    }
    fn dde_callback(&mut self, args: [u16; 14], host: &mut impl Host) -> Result<u16> {
        let Some(proc) = self.user.dde else {
            return Ok(0);
        };
        let r = self.invoke_words(proc, &args, host)?;
        self.reg[2] = 0;
        Ok(r)
    }
    pub(super) fn dde_service(&mut self, op: Api, host: &mut impl Host) -> Result<u16> {
        self.reg[2] = 0;
        match op {
            DdeKeepStringHandle => {
                let id = self.dword_arg()?;
                let instance = self.dword_arg()?;
                if instance != 1 || !self.dde_string(id) {
                    return self.dde_fail(INVALID);
                }
                let e = &mut self.user.dde_strings[id as usize - 1];
                e.1 = e.1.saturating_add(1);
                Ok(1)
            }
            DdeCreateDataHandle => {
                self.pop()?;
                self.pop()?;
                let item = self.dword_arg()?;
                let offset = self.dword_arg()?;
                let len = self.dword_arg()?;
                let p = self.ptr()?;
                let instance = self.dword_arg()?;
                if instance != 1 || self.user.dde.is_none() || item != 0 && !self.dde_string(item) {
                    return self.dde_fail(INVALID);
                }
                self.dde_data(p, len as usize, offset as usize)
            }
            DdeGetData | DdeAccessData | DdeUnaccessData | DdeFreeDataHandle => {
                let (off, cap) = if matches!(op, DdeGetData) {
                    (self.dword_arg()? as usize, self.dword_arg()? as usize)
                } else {
                    (0, 0)
                };
                let p = if matches!(op, DdeGetData | DdeAccessData) {
                    self.ptr()?
                } else {
                    (0, 0)
                };
                let i = (self.dword_arg()? as usize).wrapping_sub(1);
                let Some(d) = self.user.exchange.data.get_mut(i).and_then(Option::as_mut) else {
                    return self.dde_fail(INVALID);
                };
                let (seg, len) = (d.seg, d.len);
                match op {
                    DdeGetData => {
                        let n = len.saturating_sub(off);
                        if p == (0, 0) {
                            return self.ret32(n as u32);
                        }
                        let n = n.min(cap);
                        if n != 0 {
                            let b = self.bytes_at((seg, off as u16), n)?.to_vec();
                            self.buffer(p, n)?.copy_from_slice(&b)
                        }
                        self.ret32(n as u32)
                    }
                    DdeAccessData => {
                        d.access = d.access.saturating_add(1);
                        if p != (0, 0) {
                            self.store32(p, len as u32)?
                        }
                        self.ret32(long((seg, 0)))
                    }
                    DdeUnaccessData => {
                        if d.access == 0 {
                            return self.dde_fail(INVALID);
                        }
                        d.access -= 1;
                        Ok(1)
                    }
                    _ => {
                        if d.access != 0 {
                            return self.dde_fail(INVALID);
                        }
                        self.user.exchange.data[i] = None;
                        self.free_block(seg)?;
                        Ok(1)
                    }
                }
            }
            DdeConnect => {
                let ctx = self.ptr()?;
                let topic = self.dword_arg()?;
                let svc = self.dword_arg()?;
                let instance = self.dword_arg()?;
                if instance != 1 || self.user.dde.is_none() {
                    return self.dde_fail(INVALID);
                }
                if !self.dde_string(svc)
                    || !self.dde_string(topic)
                    || !self.user.services.contains(&(svc as u16))
                {
                    return self.dde_fail(NO_CONV);
                }
                let (s, t) = (svc as u16, topic as u16);
                if self.dde_callback(
                    [0x1062, 0, 0, 0, 0, t, 0, s, 0, 0, ctx.0, ctx.1, 0, 1],
                    host,
                )? == 0
                    || self.user.dde.is_none()
                {
                    return self.dde_fail(NO_CONV);
                }
                if self.user.exchange.conversations.iter().flatten().count() >= 16 {
                    return self.dde_fail(0x4008);
                }
                let h = slot(
                    &mut self.user.exchange.conversations,
                    Conversation {
                        service: s,
                        topic: t,
                        user: 0,
                    },
                );
                self.dde_callback([0x8072, 0, 0, h, 0, t, 0, s, 0, 0, 0, 0, 0, 1], host)?;
                Ok(h)
            }
            DdeDisconnect | DdeQueryConvInfo | DdeSetUserHandle | DdeClientTransaction => {
                let (result, timeout, kind, fmt, item) = if matches!(op, DdeClientTransaction) {
                    (
                        self.ptr()?,
                        self.dword_arg()?,
                        self.pop()?,
                        self.pop()?,
                        self.ptr()?,
                    )
                } else {
                    ((0, 0), 0, 0, 0, (0, 0))
                };
                let (arg, transaction) = if matches!(op, DdeQueryConvInfo | DdeSetUserHandle) {
                    (self.ptr()?, self.dword_arg()?)
                } else {
                    ((0, 0), 0)
                };
                let id = self.dword_arg()?;
                let (len, p) = if matches!(op, DdeClientTransaction) {
                    (self.dword_arg()?, self.ptr()?)
                } else {
                    (0, (0, 0))
                };
                let i = (id as usize).wrapping_sub(1);
                let Some(c) = self.user.exchange.conversations.get(i).copied().flatten() else {
                    return self.dde_fail(NO_CONV);
                };
                let h = id as u16;
                match op {
                    DdeDisconnect => {
                        self.user.exchange.conversations[i] = None;
                        self.dde_callback(
                            [0x80c2, 0, 0, h, 0, c.topic, 0, c.service, 0, 0, 0, 0, 0, 1],
                            host,
                        )?;
                        Ok(1)
                    }
                    DdeSetUserHandle => {
                        if transaction != u32::MAX {
                            return self.dde_fail(0x4011);
                        }
                        self.user.exchange.conversations[i].as_mut().unwrap().user = long(arg);
                        Ok(1)
                    }
                    DdeQueryConvInfo => {
                        let size = (self.read32(arg, 0)? as usize).min(62);
                        if size < 4 {
                            return self.dde_fail(INVALID);
                        }
                        let mut b = [0u8; 62];
                        for (at, value) in [
                            (0, size as u32),
                            (4, c.user),
                            (8, id),
                            (12, c.service as u32),
                            (16, c.service as u32),
                            (20, c.topic as u32),
                        ] {
                            b[at..at + 4].copy_from_slice(&value.to_le_bytes())
                        }
                        b[32] = 0x11;
                        b[34] = 2;
                        self.buffer(arg, size)?.copy_from_slice(&b[..size]);
                        Ok(size as u16)
                    }
                    _ => {
                        if timeout == u32::MAX || !matches!(kind, 0x20b0 | 0x4090 | 0x4050) {
                            return self.dde_fail(0x4009);
                        }
                        let owned = len != 0 && len != u32::MAX;
                        let data = if owned {
                            let d = self.dde_data(p, len as usize, 0)?;
                            if d == 0 {
                                return Ok(0);
                            }
                            d
                        } else if len == u32::MAX {
                            p.1
                        } else {
                            0
                        };
                        let reply = self.dde_callback(
                            [
                                kind, fmt, 0, h, 0, c.topic, item.0, item.1, 0, data, 0, 0, 0, 0,
                            ],
                            host,
                        )?;
                        if owned
                            && let Some(entry) = self
                                .user
                                .exchange
                                .data
                                .get_mut(data as usize - 1)
                                .and_then(Option::take)
                        {
                            self.free_block(entry.seg)?
                        }
                        if result != (0, 0) {
                            self.store32(result, if kind == 0x20b0 { 0 } else { reply as u32 })?
                        }
                        if reply == 0 {
                            return self.dde_fail(0x4009);
                        }
                        Ok(if kind == 0x20b0 { reply } else { 1 })
                    }
                }
            }
            NddeGetWindow | NddeIsSharingAllowed => Ok(0),
            NddeIsValidShareName | NddeIsValidPassword | NddeIsValidTopic => {
                let p = self.ptr()?;
                let s = self.optional_text(p)?;
                let valid = match op {
                    NddeIsValidPassword => s.len() <= 8,
                    NddeIsValidShareName => {
                        !s.is_empty()
                            && s.len() <= 256
                            && !s.contains(['\\', '/', '*', '?', '|', ':', ',', ';'])
                    }
                    _ => !s.is_empty() && s.len() <= 255 && !s.contains(['|', ',', ';']),
                };
                Ok((valid && !s.chars().any(char::is_control)) as u16)
            }
            NddeShareAdd | NddeShareDel | NddeShareGetInfo | NddeShareSetInfo => {
                // The guest has no Network DDE service. Don't inspect supplied passwords.
                let words = match op {
                    NddeShareAdd => 7,
                    NddeShareDel => 5,
                    NddeShareGetInfo => 13,
                    _ => 10,
                };
                for _ in 0..words {
                    self.pop()?;
                }
                Ok(1)
            }
            _ => Err(Error::UnsupportedWindow),
        }
    }
}
