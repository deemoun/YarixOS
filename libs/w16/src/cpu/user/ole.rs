//! Task-local OLE 1 objects. File links resolve only inside the private drive.
use super::*;
use Api::*;
const BAD_OBJECT: u16 = 16;
const STREAM: u16 = 13;
const FORMAT: u16 = 14;
const LIMIT: usize = 32768;
#[derive(Default)]
pub(super) struct Objects {
    entries: Vec<Option<Object>>,
    clip: Option<Object>,
}
#[derive(Clone, Default)]
struct Object {
    doc: u16,
    title: String,
    class: String,
    path: Option<String>,
    hosts: (String, String),
    data: Vec<u8>,
    format: u16,
    options: u16,
    target: u16,
    open: bool,
}
fn token(i: usize) -> u32 {
    0x6f000001 + i as u32
}
fn index_of(h: u32) -> usize {
    h.wrapping_sub(token(0)) as usize
}
fn field(dst: &mut Vec<u8>, s: &str) {
    dst.extend_from_slice(&(s.len() as u32 + 1).to_le_bytes());
    dst.extend_from_slice(s.as_bytes());
    dst.push(0)
}
impl Object {
    fn kind(&self) -> u32 {
        if self.path.is_some() { 1 } else { 2 }
    }
    fn encode(&self) -> Option<Vec<u8>> {
        // EmbeddedObject, native payload and empty presentation.
        if self.path.is_some() {
            return None;
        }
        let mut v = Vec::new();
        for n in [0x501u32, 2] {
            v.extend_from_slice(&n.to_le_bytes())
        }
        field(&mut v, &self.class);
        field(&mut v, "");
        field(&mut v, &self.title);
        v.extend_from_slice(&(self.data.len() as u32).to_le_bytes());
        v.extend_from_slice(&self.data);
        v.extend_from_slice(&0x501u32.to_le_bytes());
        v.extend_from_slice(&0u32.to_le_bytes());
        Some(v)
    }
}
impl Cpu {
    pub(super) fn release_document(&mut self, doc: u16) {
        for slot in &mut self.user.objects.entries {
            if slot.as_ref().is_some_and(|o| o.doc == doc) {
                *slot = None;
            }
        }
    }
    pub(in crate::cpu) fn clear_object_clip(&mut self) {
        self.user.objects.clip = None;
    }

    pub(super) fn next_object(&mut self, doc: u16, p: Ptr) -> Result<()> {
        let prev = self.read32(p, 0)?;
        let start = if prev == 0 { 0 } else { index_of(prev) + 1 };
        let next = self
            .user
            .objects
            .entries
            .iter()
            .enumerate()
            .skip(start)
            .find(|(_, o)| o.as_ref().is_some_and(|x| x.doc == doc))
            .map_or(0, |(i, _)| token(i));
        self.store32(p, next)
    }
    fn new_object(&mut self, o: Object, out: Ptr) -> Result<u16> {
        let list = &mut self.user.objects.entries;
        let i = list.iter().position(Option::is_none).unwrap_or(list.len());
        if i >= 32 {
            return Ok(4);
        }
        self.store32(out, token(i))?;
        let list = &mut self.user.objects.entries;
        if i == list.len() {
            list.push(None)
        }
        list[i] = Some(o);
        Ok(0)
    }
    fn stream_io(
        &mut self,
        stream: Ptr,
        bytes: &mut [u8],
        write: bool,
        host: &mut impl Host,
    ) -> Result<bool> {
        if bytes.is_empty() {
            return Ok(true);
        }
        if stream == (0, 0) || bytes.len() > 65535 {
            return Ok(false);
        }
        let table = ptr32(self.read32(stream, 0)?);
        if table == (0, 0) {
            return Ok(false);
        }
        let proc = ptr32(self.read32(table, if write { 4 } else { 0 })?);
        if proc.0 == 0 || proc.0 == GATE {
            return Ok(false);
        }
        let h = self.guest_block(bytes.len())?;
        if h == 0 {
            return Ok(false);
        }
        if write {
            self.buffer((h, 0), bytes.len())?.copy_from_slice(bytes)
        }
        let n = self.invoke_words(
            proc,
            &[stream.0, stream.1, h, 0, 0, bytes.len() as u16],
            host,
        )?;
        let ok = n as usize == bytes.len() && self.reg[2] == 0;
        if ok && !write {
            bytes.copy_from_slice(self.bytes_at((h, 0), bytes.len())?)
        }
        self.free_block(h)?;
        Ok(ok)
    }
    fn load_object(&mut self, p: Ptr, host: &mut impl Host) -> Result<Option<Object>> {
        let mut header = [0; 8];
        if !self.stream_io(p, &mut header, false, host)? || header[4..] != 2u32.to_le_bytes() {
            return Ok(None);
        }
        let mut fields = Vec::new();
        for limit in [255, 255, 255, LIMIT] {
            let mut size = [0; 4];
            if !self.stream_io(p, &mut size, false, host)? {
                return Ok(None);
            }
            let n = u32::from_le_bytes(size) as usize;
            if n > limit {
                return Ok(None);
            }
            let mut data = vec![0; n];
            if !self.stream_io(p, &mut data, false, host)? {
                return Ok(None);
            }
            fields.push(data)
        }
        if !self.stream_io(p, &mut header, false, host)? || header[4..] != [0; 4] {
            return Ok(None);
        }
        Ok(Some(Object {
            class: String::from_utf8_lossy(&fields[0])
                .trim_end_matches('\0')
                .into(),
            data: fields.pop().unwrap(),
            format: 1,
            ..Default::default()
        }))
    }
    pub(super) fn ole(&mut self, op: Api, host: &mut impl Host) -> Result<u16> {
        match op {
            OleQueryLinkFromClip | OleQueryCreateFromClip => {
                self.pop()?;
                self.pop()?;
                self.ptr()?;
                return Ok(
                    if self
                        .user
                        .objects
                        .clip
                        .as_ref()
                        .is_some_and(|o| matches!(op, OleQueryCreateFromClip) || o.path.is_some())
                    {
                        0
                    } else {
                        1
                    },
                );
            }
            OleCreate
            | OleCreateFromFile
            | OleCreateLinkFromFile
            | OleCreateFromClip
            | OleCreateLinkFromClip
            | OleLoadFromStream
            | OleClone
            | OleObjectConvert => {
                if !matches!(op, OleLoadFromStream | OleClone | OleObjectConvert) {
                    self.pop()?;
                    self.pop()?;
                }
                let out = self.ptr()?;
                let name = self.ptr()?;
                let doc = self.dword_arg()?;
                self.ptr()?;
                let (source, class, path) = match op {
                    OleClone => (self.ptr()?, (0, 0), (0, 0)),
                    OleObjectConvert => {
                        let class = self.ptr()?;
                        (self.ptr()?, class, (0, 0))
                    }
                    OleLoadFromStream => {
                        self.ptr()?;
                        (self.ptr()?, (0, 0), (0, 0))
                    }
                    OleCreateFromClip | OleCreateLinkFromClip => {
                        self.ptr()?;
                        ((0, 0), (0, 0), (0, 0))
                    }
                    _ => {
                        if matches!(op, OleCreateLinkFromFile) {
                            self.ptr()?;
                        }
                        let path = if matches!(op, OleCreate) {
                            (0, 0)
                        } else {
                            self.ptr()?
                        };
                        let class = self.ptr()?;
                        self.ptr()?;
                        ((0, 0), class, path)
                    }
                };
                if out == (0, 0) {
                    return Ok(BAD_OBJECT);
                }
                self.store32(out, 0)?;
                if doc > 65535
                    || !matches!(
                        self.user
                            .ole_clients
                            .get((doc as u16).wrapping_sub(256) as usize),
                        Some(Some(_))
                    )
                {
                    return Ok(BAD_OBJECT);
                }
                let title = self.optional_text(name)?;
                let class = self.optional_text(class)?;
                if title.len() > 254 || class.len() > 254 {
                    return Ok(FORMAT);
                }
                let mut o = match op {
                    OleClone | OleObjectConvert => {
                        let Some(src) = self
                            .user
                            .objects
                            .entries
                            .get(index_of(long(source)))
                            .and_then(Option::as_ref)
                        else {
                            return Ok(BAD_OBJECT);
                        };
                        if matches!(op, OleObjectConvert)
                            && !class.eq_ignore_ascii_case(&src.class)
                            && !class.eq_ignore_ascii_case("Package")
                        {
                            return Ok(FORMAT);
                        }
                        let mut o = src.clone();
                        if matches!(op, OleObjectConvert) {
                            o.class = class;
                            o.path = None
                        }
                        o
                    }
                    OleCreateFromClip | OleCreateLinkFromClip => {
                        let Some(o) = self.user.objects.clip.clone() else {
                            return Ok(11);
                        };
                        if matches!(op, OleCreateLinkFromClip) && o.path.is_none() {
                            return Ok(11);
                        }
                        o
                    }
                    OleLoadFromStream => {
                        let Some(o) = self.load_object(source, host)? else {
                            return Ok(STREAM);
                        };
                        o
                    }
                    _ => {
                        let mut obj = Object {
                            class: if class.is_empty() {
                                "Package".into()
                            } else {
                                class
                            },
                            options: 1,
                            ..Default::default()
                        };
                        if !matches!(op, OleCreate) {
                            let Some(key) = self.drive.path(self.string(path)?) else {
                                return Ok(FORMAT);
                            };
                            let Some(b) = self.drive.files.get(&key).filter(|b| b.len() <= LIMIT)
                            else {
                                return Ok(FORMAT);
                            };
                            obj.data = b.clone();
                            obj.format = 1;
                            if matches!(op, OleCreateLinkFromFile) {
                                obj.path = Some(key)
                            }
                        }
                        obj
                    }
                };
                o.doc = doc as u16;
                o.title = title;
                o.open = false;
                return self.new_object(o, out);
            }
            _ => {}
        }
        // Consume the complete call before validating the token. Applications often
        // probe objects after a cancelled operation.
        let (p, q, n) = match op {
            OleSetTargetDevice | OleEnumFormats | OleSetLinkUpdateOptions => {
                ((0, 0), (0, 0), self.pop()?)
            }
            OleSetData => {
                let h = self.pop()?;
                ((h, 0), (0, 0), self.pop()?)
            }
            OleGetData => {
                let p = self.ptr()?;
                (p, (0, 0), self.pop()?)
            }
            OleSetHostNames => {
                let b = self.ptr()?;
                (self.ptr()?, b, 0)
            }
            OleDraw => {
                self.pop()?;
                self.ptr()?;
                let r = self.ptr()?;
                (r, (0, 0), self.pop()?)
            }
            OleActivate => {
                let rect = self.ptr()?;
                self.pop()?;
                let show = self.pop()?;
                self.pop()?;
                let verb = self.pop()?;
                (rect, (0, show), verb)
            }
            OleQueryType
            | OleQueryBounds
            | OleGetLinkUpdateOptions
            | OleRename
            | OleQuerySize
            | OleSaveToStream => (self.ptr()?, (0, 0), 0),
            _ => ((0, 0), (0, 0), 0),
        };
        let i = index_of(self.dword_arg()?);
        let Some(o) = self.user.objects.entries.get(i).and_then(Option::as_ref) else {
            return Ok(if matches!(op, OleEnumFormats | OleQueryReleaseMethod) {
                0
            } else {
                BAD_OBJECT
            });
        };
        match op {
            OleRelease | OleDelete => self.user.objects.entries[i] = None,
            OleCopyToClipboard => self.user.objects.clip = Some(o.clone()),
            OleQueryType => self.store32(p, o.kind())?,
            OleQuerySize => {
                let size = o.encode().map_or(o.data.len(), |v| v.len());
                self.store32(p, size as u32)?
            }
            OleQueryBounds => {
                for (dst, v) in self
                    .buffer(p, 8)?
                    .chunks_exact_mut(2)
                    .zip([0i16, 0, 2540, -1270])
                {
                    dst.copy_from_slice(&v.to_le_bytes())
                }
            }
            OleRename => {
                let s = self.optional_text(p)?;
                if s.len() > 254 {
                    return Ok(FORMAT);
                }
                self.user.objects.entries[i].as_mut().unwrap().title = s
            }
            OleSetHostNames => {
                let names = (self.optional_text(p)?, self.optional_text(q)?);
                if names.0.len() + names.1.len() > 512 {
                    return Ok(FORMAT);
                }
                self.user.objects.entries[i].as_mut().unwrap().hosts = names
            }
            OleSetTargetDevice => self.user.objects.entries[i].as_mut().unwrap().target = n,
            OleEnumFormats => return Ok(if n == 0 { o.format } else { 0 }),
            OleGetData => {
                if n == 0 || n != o.format {
                    return Ok(FORMAT);
                }
                let b = o.data.clone();
                let h = self.guest_block(b.len())?;
                if h == 0 {
                    return Ok(4);
                }
                self.buffer((h, 0), b.len())?.copy_from_slice(&b);
                self.buffer(p, 2)?.copy_from_slice(&h.to_le_bytes());
                return Ok(2);
            }
            OleSetData => {
                let Some(s) = self
                    .seg(p.0)
                    .ok()
                    .filter(|s| s.data && s.bytes.len() <= LIMIT)
                else {
                    return Ok(FORMAT);
                };
                let bytes = s.bytes.to_vec();
                let obj = self.user.objects.entries[i].as_mut().unwrap();
                obj.data = bytes;
                obj.format = n;
            }
            OleSaveToStream => {
                let Some(mut b) = o.encode() else {
                    return Ok(FORMAT);
                };
                if !self.stream_io(p, &mut b, true, host)? {
                    return Ok(STREAM);
                }
            }
            OleUpdate | OleReconnect => {
                if let Some(key) = &o.path {
                    let Some(bytes) = self.drive.files.get(key).filter(|b| b.len() <= LIMIT) else {
                        return Ok(FORMAT);
                    };
                    self.user.objects.entries[i].as_mut().unwrap().data = bytes.clone()
                } else if matches!(op, OleReconnect) {
                    return Ok(FORMAT);
                }
            }
            OleSetLinkUpdateOptions => {
                if o.path.is_none() || !(1..=3).contains(&n) {
                    return Ok(FORMAT);
                }
                self.user.objects.entries[i].as_mut().unwrap().options = n
            }
            OleGetLinkUpdateOptions => {
                if o.path.is_none() {
                    return Ok(FORMAT);
                }
                let v = o.options;
                self.buffer(p, 2)?.copy_from_slice(&v.to_le_bytes())
            }
            OleDraw => {
                let title = o.title.clone();
                let x = self.read_at(p, 0)?;
                let y = self.read_at(p, 2)?;
                let h = self.guest_block(title.len() + 1)?;
                if h == 0 {
                    return Ok(4);
                }
                self.put_string((h, 0), title.len() + 1, &title)?;
                for v in [n, x, y, h, 0, title.len() as u16] {
                    self.push(v)?
                }
                let ok = self.visual(TextOut, host)?;
                self.free_block(h)?;
                if ok == 0 {
                    return Ok(FORMAT);
                }
            }
            OleQueryOpen => return Ok(if o.open { 0 } else { 18 }),
            OleActivate => {
                if n != 0 || q.1 == 0 {
                    return Ok(FORMAT);
                }
                let title = o.title.clone();
                let preview = if o.format == 1
                    && o.data
                        .iter()
                        .all(|&b| b == 0 || b.is_ascii_graphic() || b.is_ascii_whitespace())
                {
                    clipboard::decode(&o.data[..o.data.len().min(512)])
                } else {
                    alloc::format!("{} ({} bytes)", o.class, o.data.len())
                };
                self.user.objects.entries[i].as_mut().unwrap().open = true;
                let r = host.message(&title, &preview);
                self.user.objects.entries[i].as_mut().unwrap().open = false;
                r?;
            }
            OleClose => self.user.objects.entries[i].as_mut().unwrap().open = false,
            // Operations above complete synchronously. No deferred release exists.
            OleQueryReleaseStatus | OleQueryReleaseError | OleQueryReleaseMethod => return Ok(0),
            _ => return Err(Error::UnsupportedWindow),
        }
        Ok(0)
    }
}
