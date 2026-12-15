use super::*;
#[derive(Default)]
pub(super) struct State {
    pub active: u16,
    maximized: Option<(u16, [i16; 4])>,
}
impl Cpu {
    fn mdi_ids(&self) -> Vec<u16> {
        self.user
            .children
            .iter()
            .enumerate()
            .filter(|(_, c)| c.parent == 0x300 && !c.destroyed && c.visible)
            .map(|(i, _)| 0x400 + i as u16)
            .collect()
    }
    pub(super) fn mdi_window(&self, id: u16, cmd: u16) -> u16 {
        if id == 1 && cmd == 5 {
            return 0x300;
        }
        let ids = self.mdi_ids();
        if id == 0x300 && cmd == 5 {
            return self.user.workspace.active;
        }
        let Some(i) = ids.iter().position(|h| *h == id) else {
            return 0;
        };
        match cmd {
            0 => ids[0],
            1 => ids[ids.len() - 1],
            2 => ids.get(i + 1).copied().unwrap_or(0),
            3 if i > 0 => ids[i - 1],
            _ => 0,
        }
    }
    pub(super) fn activate_mdi(&mut self, mut id: u16) {
        // A click in a nested control also brings its document forward.
        for _ in 0..64 {
            let Some(c) = self.user.children.get(id.wrapping_sub(0x400) as usize) else {
                return;
            };
            if c.parent == 0x300 {
                break;
            }
            id = c.parent;
        }
        if !self
            .user
            .children
            .get(id.wrapping_sub(0x400) as usize)
            .is_some_and(|c| c.parent == 0x300 && !c.destroyed && c.visible)
        {
            return;
        }
        if self.user.workspace.maximized.is_some_and(|v| v.0 != id) {
            self.restore_mdi();
            self.maximize_mdi(id);
        }
        if self.user.workspace.active == id {
            return;
        }
        self.user.workspace.active = id;
        self.user.focus = id;
    }
    fn restore_mdi(&mut self) {
        if let Some((id, rect)) = self.user.workspace.maximized.take() {
            self.user.children[(id - 0x400) as usize].rect = rect;
            self.mdi_resized(id, 0);
        }
    }
    fn maximize_mdi(&mut self, id: u16) {
        let (w, h) = self.client_size();
        let c = &mut self.user.children[(id - 0x400) as usize];
        self.user.workspace.maximized = Some((id, c.rect));
        c.rect = [0, 0, w.min(4096) as i16, h.min(4096) as i16];
        self.mdi_resized(id, 2);
    }
    pub(super) fn mdi_closed(&mut self, id: u16) {
        if self.user.workspace.active == id {
            self.user.workspace.maximized = None;
            let next = self.mdi_ids().last().copied().unwrap_or(0);
            self.user.workspace.active = next;
            self.user.focus = if next == 0 { 1 } else { next };
        }
    }
    pub(super) fn mdi_message(
        &mut self,
        msg: u16,
        wp: u16,
        lp: (u16, u16),
        host: &mut impl Host,
    ) -> Result<u16> {
        let ids = self.mdi_ids();
        let active = self.user.workspace.active;
        self.reg[2] = 0;
        match msg {
            0x229 => {
                self.reg[2] = self.user.workspace.maximized.is_some() as u16;
                return Ok(active);
            }
            0x221 if ids.contains(&wp) => {
                self.push(wp)?;
                self.user_call(Api::DestroyWindow, host)?;
            }
            0x222 => self.activate_mdi(wp),
            0x223 if self.user.workspace.maximized.is_some_and(|v| v.0 == wp) => self.restore_mdi(),
            0x224 if !ids.is_empty() => {
                let i = ids
                    .iter()
                    .position(|&id| id == if wp == 0 { active } else { wp })
                    .unwrap_or(0);
                self.activate_mdi(ids[(i + if lp.1 == 0 { 1 } else { ids.len() - 1 }) % ids.len()]);
            }
            0x225 if ids.contains(&wp) => {
                self.restore_mdi();
                self.activate_mdi(wp);
                self.maximize_mdi(wp)
            }
            0x226 | 0x227 => {
                self.restore_mdi();
                let (w, h) = self.client_size();
                let layout = if msg == 0x227 {
                    mdi::Layout::Cascade
                } else if wp & 1 != 0 {
                    mdi::Layout::Horizontal
                } else {
                    mdi::Layout::Vertical
                };
                for (i, &id) in ids.iter().enumerate() {
                    self.user.children[(id - 0x400) as usize].rect =
                        layout.rect(i, ids.len(), w.min(4096) as i16, h.min(4096) as i16);
                    self.mdi_resized(id, 0);
                }
            }
            _ => return Ok(0),
        }
        Ok(1)
    }
}
