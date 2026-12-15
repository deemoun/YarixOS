//! One private checkpoint per editor. All storage work runs on a worker.
use super::*;
use yarixos_rt::{Error, Result, process, sysinfo, time};
const LIMIT: usize = 4 * 1024 * 1024;

fn directory() -> Result<String> {
    let uid = fs::raw::identity(yarixos_rt::abi::identity::UID, 0, 0)?;
    Ok(format!("/data/AppSettings/drafts-{uid}"))
}

fn identity() -> Result<String> {
    let pid = process::pid();
    let start = sysinfo::processes()?
        .into_iter()
        .find(|p| p.pid == pid)
        .ok_or(Error::NOT_FOUND)?
        .start_ns;
    Ok(format!(
        "{pid}-{start}-{}.txt",
        time::wall_clock_ns().unwrap_or(0)
    ))
}

fn recover() -> Result<Option<(String, String)>> {
    let dir = directory()?;
    if !fs::exists(&dir) {
        return Ok(None);
    }
    let live = sysinfo::processes()?;
    let mut best = None;
    for entry in fs::read_dir(&dir)?.flatten() {
        let Some(stem) = entry.name.strip_suffix(".txt") else {
            continue;
        };
        let mut parts = stem.split('-').map(str::parse::<u64>);
        let (Some(Ok(pid)), Some(Ok(start)), Some(Ok(stamp)), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if live.iter().any(|p| p.pid == pid && p.start_ns == start) {
            continue;
        }
        let path = format!("{dir}/{}", entry.name);
        if fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= LIMIT as u64)
            && best.as_ref().is_none_or(|(t, _)| stamp > *t)
        {
            best = Some((stamp, path));
        }
    }
    let Some((_, path)) = best else {
        return Ok(None);
    };
    let text = fs::read_to_string(&path)?;
    let claimed = format!("{dir}/{}", identity()?);
    fs::rename(&path, &claimed)?;
    fs::sync()?;
    Ok(Some((claimed, text)))
}

#[derive(Default)]
pub(super) struct Draft {
    path: Option<String>,
    revision: Option<u64>,
    busy: bool,
    clear: bool,
    closing: bool,
}

impl Editor {
    pub(super) fn start_drafts(&mut self, ui: &mut Ui<Msg>, restore: bool) {
        self.cx.every(5000, Msg::Checkpoint);
        if restore {
            let rev = ui.text_revision(self.area);
            let _ = self.cx.task(recover, move |r| Msg::Recovered(rev, r));
        }
    }

    pub(super) fn recovered(
        &mut self,
        ui: &mut Ui<Msg>,
        rev: u64,
        result: Result<Option<(String, String)>>,
    ) {
        match result {
            Ok(Some((path, text)))
                if self.doc.path.is_none()
                    && !self.modified(ui)
                    && ui.text_revision(self.area) == rev
                    && !self.draft.busy =>
            {
                ui.load_text(self.area, text);
                let revision = ui.text_revision(self.area);
                self.doc.saved_rev = revision.wrapping_sub(1);
                self.draft.path = Some(path);
                self.draft.revision = Some(revision);
                self.refresh(ui);
                self.notice(ui, "Recovered draft. Save As to keep this copy.");
                println!(
                    "editor: recovered draft ({} bytes)",
                    ui.text(self.area).len()
                );
            }
            Ok(None) => {}
            _ => self.say(ui, "Draft unavailable. Try editor --recover later."),
        }
    }

    pub(super) fn forget_draft(&mut self, ui: &mut Ui<Msg>, close: bool) {
        self.draft.clear = true;
        self.draft.closing |= close;
        self.checkpoint(ui);
    }

    pub(super) fn checkpoint(&mut self, ui: &mut Ui<Msg>) {
        if self.draft.busy {
            return;
        }
        let rev = ui.text_revision(self.area);
        let remove = self.draft.clear || !self.modified(ui);
        if remove && self.draft.path.is_none() {
            self.draft.clear = false;
            if self.draft.closing {
                self.cx.quit(0)
            }
            return;
        }
        if !remove && self.draft.revision == Some(rev) {
            return;
        }
        let text = if remove {
            None
        } else {
            let value = ui.text(self.area);
            let mut copy = String::new();
            if value.len() > LIMIT || copy.try_reserve_exact(value.len()).is_err() {
                self.say(ui, "Draft skipped. Save manually (4 MiB autosave limit).");
                return;
            }
            copy.push_str(value);
            Some(copy)
        };
        let path = self.draft.path.clone();
        let submitted = self.cx.task(
            move || {
                if let Some(text) = text {
                    let path = match path {
                        Some(p) => p,
                        None => {
                            let dir = directory()?;
                            fs::create_dir_all("/data/AppSettings")?;
                            if !fs::exists(&dir) {
                                fs::raw::mkdir_mode(&dir, 0o700)?;
                            }
                            format!("{dir}/{}", identity()?)
                        }
                    };
                    fs::write_atomic(&path, text.as_bytes())?;
                    Ok(Some(path))
                } else {
                    if let Some(p) = path {
                        match fs::remove_file(&p) {
                            Err(Error::NOT_FOUND) => {}
                            r => r?,
                        }
                        fs::sync()?;
                    }
                    Ok(None)
                }
            },
            move |result| Msg::CheckpointDone(rev, result),
        );
        self.draft.busy = submitted.is_ok();
        if !self.draft.busy {
            self.say(ui, "Draft worker unavailable. Save manually.");
            if self.draft.closing {
                self.cx.quit(0)
            }
        }
    }

    pub(super) fn completed(&mut self, ui: &mut Ui<Msg>, rev: u64, r: Result<Option<String>>) {
        self.draft.busy = false;
        match r {
            Ok(path) => {
                self.draft.revision = path.as_ref().map(|_| rev);
                self.draft.path = path;
                if self.draft.path.is_none() {
                    self.draft.clear = false;
                }
                if self.draft.clear || self.draft.closing {
                    self.checkpoint(ui)
                }
            }
            Err(_) => {
                self.say(ui, "Draft update failed. Save manually.");
                if self.draft.closing {
                    self.cx.quit(0)
                }
            }
        }
    }
}
