//! HDA codec topology and analogue signal routing, independent of DMA.
pub(super) trait Routing {
    fn verb(&self, nid: u32, verb: u32) -> Option<u32>;
    fn nodes(&self, nid: u32) -> Option<core::ops::Range<u32>> {
        let n = self.verb(nid, 0xf0004)?;
        let first = (n >> 16) & 255;
        Some(first..(first + (n & 255)).min(128))
    }
    // Follow connections upstream. Breadth-first traversal bounds cycles and
    // prefers short paths. Each predecessor remembers its expanded input index.
    fn route(&self, group: u32, start: u32, capture: bool) -> Option<u32> {
        let nodes = self.nodes(group)?;
        let mut parent = [None; 128];
        let mut queue = [0u32; 128];
        queue[0] = start;
        let mut tail = 1;
        let mut head = 0;
        while head < tail {
            let node = queue[head];
            head += 1;
            let cap = self.verb(node, 0xf0009)?;
            let ty = (cap >> 20) & 15;
            if node != start
                && if capture {
                    ty == 4 && self.verb(node, 0xf000c)? & 32 != 0 && {
                        let cfg = self.verb(node, 0xf1c00)?;
                        cfg >> 30 != 1 && matches!((cfg >> 20) & 15, 8 | 10)
                    }
                } else {
                    ty == 0 && cap & 0x201 == 1
                }
            {
                let mut at = node;
                let mut selected = None;
                loop {
                    let c = self.verb(at, 0xf0009)?;
                    if c & 1024 != 0 {
                        self.verb(at, 0x70500)?;
                    }
                    let amp = if c & 8 != 0 { at } else { group };
                    if c & 4 != 0 {
                        let gain = self.verb(amp, 0xf0012)? & 127;
                        self.verb(at, 0x3b000 | gain)?;
                    }
                    if let Some(index) = selected {
                        if (c >> 20) & 15 != 2 && self.verb(at, 0xf000e)? & 127 > 1 {
                            self.verb(at, 0x70100 | index)?;
                        }
                    }
                    if c & 2 != 0 {
                        let gain = self.verb(amp, 0xf000d)? & 127;
                        let index = selected.unwrap_or(0);
                        if index > 15 {
                            return None;
                        }
                        self.verb(at, 0x37000 | (index << 8) | gain)?;
                    }
                    if at == start {
                        break;
                    }
                    let (prev, index) = parent[at as usize]?;
                    at = prev;
                    selected = Some(index);
                }
                return Some(node);
            }
            if node != start && !matches!(ty, 2 | 3) {
                continue;
            }
            let list = self.verb(node, 0xf000e)?;
            let bits = if list & 128 != 0 { 16 } else { 8 };
            let mut last = 0;
            let mut index = 0;
            let mut packed = 0;
            for i in 0..list & 127 {
                if i % (32 / bits) == 0 {
                    packed = self.verb(node, 0xf0200 | i)?;
                }
                let flag = 1 << (bits - 1);
                let end = packed & (flag - 1);
                let begin = if packed & flag == 0 { end } else { last + 1 };
                packed >>= bits;
                if end >= 128 || begin > end || index + end - begin > 255 {
                    return None;
                }
                for n in begin..=end {
                    if nodes.contains(&n) && n != start && parent[n as usize].is_none() {
                        parent[n as usize] = Some((node, index));
                        queue[tail] = n;
                        tail += 1;
                    }
                    index += 1;
                }
                last = end;
            }
        }
        None
    }
}
