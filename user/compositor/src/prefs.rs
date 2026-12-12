//! Desktop preferences glue: loads [`yarixos_wm::prefs::PATH`] at startup and writes changed
//! settings back, debounced, from a small writer thread so the frame loop never waits for the
//! disk.
//!
//! * **Load** (before the engine exists, so the first frame already has the right theme): one
//!   `open` + `read` of a file of a few hundred bytes. A missing `/data` or file means
//!   defaults; any problem with the contents is reported as **one** warning line and the
//!   affected settings keep their defaults ([`yarixos_wm::prefs`] is total).
//! * **Save**: every [`yarixos_wm::HostAction::SettingChanged`] updates the in-memory document
//!   (unknown keys and comments of the file are kept) and (re)arms a [`DEBOUNCE_MS`] deadline;
//!   when it passes, the text is handed to the writer thread, which replaces the file
//!   atomically (`desktop.conf.tmp` + `rename`) and commits the volume (`sync`). Settings given on the kernel command line are never written:
//!   only what the user changes is.
//! * **Power off / reboot**: [`Store::flush_now`] writes any pending change synchronously
//!   (after an in-flight write finished) before the host powers off, which commits the disk.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use yarixos_proto::{Setting, Settings};
use yarixos_rt::fs;
use yarixos_rt::sync::{Condvar, Mutex};
use yarixos_rt::time::Instant;
use yarixos_rt::{Error, println};
use yarixos_wm::prefs::{self, Overrides, Prefs};

/// Quiet time after the last change before the file is written (a slider being dragged
/// writes once, when it stops).
pub const DEBOUNCE_MS: u64 = 400;

/// Startup settings: defaults < `hosttz=` < the file < the command line.
pub fn load<'a>(args: impl Iterator<Item = &'a str>) -> (Settings, Store) {
    let t0 = Instant::now().as_nanos();
    let mut cmd_warnings = Vec::new();
    let o = Overrides::parse(args, &mut cmd_warnings);
    for w in &cmd_warnings {
        println!("compositor: boot option: {}", w);
    }
    let (bytes, note) = match fs::read(prefs::PATH) {
        Ok(b) => (Some(b), None),
        Err(Error::NOT_FOUND) => (None, None),
        Err(e) => (None, Some(e)),
    };
    let r = prefs::resolve(bytes.as_deref(), &o);
    let us = (Instant::now().as_nanos() - t0) / 1000;
    if let Some(e) = note {
        println!(
            "compositor: warning: cannot read {}: {:?}, using defaults",
            prefs::PATH,
            e
        );
    } else if !r.file_warnings.is_empty() {
        println!(
            "compositor: warning: {}: {} problem(s) ignored, defaults used for them (first: {})",
            prefs::PATH,
            r.file_warnings.len(),
            r.file_warnings[0]
        );
    }
    println!(
        "compositor: preferences {} in {} us",
        if bytes.is_some() {
            "loaded"
        } else {
            "not found, defaults"
        },
        us
    );
    (
        r.settings,
        Store {
            doc: r.prefs,
            due: None,
            writer: None,
        },
    )
}

/// The preferences document and its pending write.
pub struct Store {
    doc: Prefs,
    /// When the debounced write is due (engine ms).
    due: Option<u64>,
    writer: Option<Arc<Shared>>,
}

#[derive(Default)]
struct Shared {
    /// Text waiting for the writer thread.
    pending: Mutex<Option<String>>,
    wake: Condvar,
    /// Held by whoever is writing the file (the thread, or `flush_now`).
    io: Mutex<Option<Error>>,
}

impl Store {
    pub fn volume(&self) -> Option<u8> { self.doc.get("volume")?.parse().ok().filter(|v| *v <= 100) }

    pub fn quick_launch(&mut self) -> Vec<String> {
        let (mut pins, from_legacy_file) = if let Some(pins) = self.doc.quick_launch() {
            (pins, false)
        } else if let Ok(text) = fs::read_to_string("/data/etc/quick-launch.conf") {
            (text.lines().map(String::from).collect(), true)
        } else {
            return alloc::vec!["/bin/files".into(), "/bin/terminal".into()];
        };
        let mut changed = from_legacy_file;
        for command in &mut pins {
            if command == "/bin/calendar" {
                *command = yarixos_wm::apps::CALENDAR.into();
                changed = true;
            }
        }
        if changed { self.set_quick_launch(&pins, 0); }
        pins
    }

    pub fn set_quick_launch(&mut self, pins: &[String], now: u64) {
        self.doc.set_quick_launch(pins);
        self.due = Some(now + DEBOUNCE_MS);
    }
    /// Records a change made by the user; the file is written [`DEBOUNCE_MS`] after the last
    /// one.
    pub fn changed(&mut self, s: &Setting, now: u64) {
        prefs::store(&mut self.doc, s);
        self.due = Some(now + DEBOUNCE_MS);
    }

    /// The debounced write's deadline, if one is pending.
    pub fn deadline(&self) -> Option<u64> {
        self.due
    }

    /// Hands the file to the writer thread if its deadline passed. Never blocks on the disk.
    pub fn tick(&mut self, now: u64) {
        if self.due.is_none_or(|d| now < d) {
            return;
        }
        self.due = None;
        let text = self.doc.to_text();
        if self.writer.is_none() {
            let sh = Arc::new(Shared::default());
            let t = sh.clone();
            match yarixos_rt::thread::Builder::new()
                .stack_size(64 * 1024)
                .spawn(move || writer(&t))
            {
                Ok(_) => self.writer = Some(sh),
                Err(e) => {
                    println!(
                        "compositor: no settings writer thread ({:?}), writing inline",
                        e
                    );
                    let _ = write_logged(&text, &mut None);
                    return;
                }
            }
        }
        if let Some(sh) = &self.writer {
            *sh.pending.lock() = Some(text);
            sh.wake.notify_one();
        }
    }

    /// Writes a pending change now (power off / reboot), after any write in flight.
    pub fn flush_now(&mut self) {
        let dirty = self.due.take().is_some();
        if let Some(sh) = &self.writer {
            let mut io = sh.io.lock();
            let queued = sh.pending.lock().take().is_some();
            if dirty || queued { let _ = write_logged(&self.doc.to_text(), &mut io); }
        } else if dirty {
            let _ = write_logged(&self.doc.to_text(), &mut None);
        }
    }
}

fn writer(sh: &Shared) {
    loop {
        {
            let mut pending = sh.pending.lock();
            while pending.is_none() { pending = sh.wake.wait(pending); }
        }
        let mut last = sh.io.lock();
        let text = sh.pending.lock().take();
        if let Some(text) = text { let _ = write_logged(&text, &mut last); }
    }
}

/// Replaces the file atomically; logs the outcome (a repeated error only once).
fn write_logged(text: &str, last: &mut Option<Error>) -> Result<(), Error> {
    let t0 = Instant::now().as_nanos();
    let r = write_atomic(text);
    match r {
        Ok(()) => {
            *last = None;
            println!(
                "compositor: settings saved to {} ({} bytes, {} us)",
                prefs::PATH,
                text.len(),
                (Instant::now().as_nanos() - t0) / 1000
            );
        }
        Err(e) if *last != Some(e) => {
            *last = Some(e);
            let why = match e {
                Error::NOT_FOUND => "no /data volume",
                Error::READ_ONLY => "/data is read-only",
                Error::NO_SPACE => "/data is full",
                _ => "I/O error",
            };
            println!(
                "compositor: settings not saved ({}: {:?}); they apply until reboot",
                why, e
            );
        }
        Err(_) => {}
    }
    r
}

fn write_atomic(text: &str) -> Result<(), Error> {
    if !fs::exists("/data") {
        return Err(Error::NOT_FOUND);
    }
    // Durable now rather than at the next background commit: we are off the frame loop, and
    // a setting the user just changed should survive a power cut.
    fs::write_atomic(prefs::PATH, text)
}
