//! Inspect local NE programs without installing them in an OS image.
use yarixos_w16::{Error, Host, Image, imports};
struct Probe {
    registration: Option<Vec<u8>>,
    trace_left: usize,
    closed: bool,
    seconds: std::cell::Cell<u16>,
}
impl Host for Probe {
    fn registration(&mut self) -> Option<Vec<u8>> {
        self.registration.take()
    }
    fn clock(&self) -> [u16; 5] {
        let t = self.seconds.get();
        self.seconds.set(t.wrapping_add(1));
        [2026, 0x101, 4, 0x1010, ((t / 8) % 60) << 8]
    }
    fn input(
        &mut self,
        frame: yarixos_w16::Frame<'_>,
        deadline: Option<u64>,
    ) -> Result<yarixos_w16::Input, Error> {
        if self.closed && deadline.is_some() {
            return Ok(yarixos_w16::Input {
                edit: None,
                event: None,
            });
        }
        if self.closed {
            return Err(Error::UnsupportedWindow);
        }
        println!(
            "Frame {:?} {} drawing operations",
            frame.title,
            frame.drawing.len()
        );
        self.closed = true;
        Ok(yarixos_w16::Input {
            event: Some([16, 0, 0, 0]),
            edit: None,
        })
    }
    fn trace(&mut self, at: (u16, u16), m: &[u8], n: &[u8], o: u16) {
        if self.trace_left > 0 {
            self.trace_left -= 1;
            println!(
                "{:04x}:{:04x} {}!{} #{o}",
                at.0,
                at.1,
                String::from_utf8_lossy(m),
                String::from_utf8_lossy(n)
            );
        }
    }
    fn fault(&mut self, r: [u16; 8], s: [u16; 4], f: u16, b: &[u8]) {
        if self.trace_left > 0 {
            println!("{r:04x?} {s:04x?} flags={f:x} {b:02x?}");
        }
    }
    fn message(&mut self, title: &str, text: &str) -> Result<u16, Error> {
        println!("MessageBox {title:?} {text:?}");
        Err(Error::UnsupportedDialog)
    }
}
fn main() {
    let mut probe = false;
    let mut trace = false;
    for path in std::env::args().skip(1) {
        if path == "--probe" {
            probe = true;
            continue;
        }
        if path == "--trace" {
            trace = true;
            continue;
        }
        if !std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 4 * 1024 * 1024) {
            eprintln!("{path}: expected a readable file up to 4 MiB");
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            eprintln!("{path}: read failed");
            continue;
        };
        let mut missing = std::collections::BTreeSet::new();
        let mut total = 0usize;
        let report = imports(&bytes, |m, id, name, known| {
            total += 1;
            if !known {
                missing.insert(format!(
                    "{}!{}",
                    String::from_utf8_lossy(m),
                    name.map(|s| String::from_utf8_lossy(s).into_owned())
                        .unwrap_or_else(|| id.to_string())
                ));
            }
        });
        println!(
            "{path} {total} records {report:?} {} distinct missing {}",
            missing.len(),
            missing.into_iter().collect::<Vec<_>>().join(" ")
        );
        if probe {
            let dir = std::path::Path::new(&path)
                .parent()
                .unwrap_or(std::path::Path::new("."));
            match Image::probe_with(&bytes, |name| {
                std::fs::read(dir.join(format!("{name}.DLL"))).ok()
            }) {
                Ok(i) => println!(
                    "{path} execution {:?}",
                    i.run_diagnostic(&mut Probe {
                        registration: std::fs::File::open(dir.join("W16RUN.REG")).ok().and_then(
                            |f| {
                                use std::io::Read;
                                let mut data = Vec::new();
                                f.take(65537).read_to_end(&mut data).ok()?;
                                Some(data)
                            }
                        ),
                        trace_left: if trace { 4096 } else { 0 },
                        seconds: Default::default(),
                        closed: false
                    })
                ),
                Err(e) => println!("{path} link {e:?}"),
            }
        } else {
            println!("link {:?}", Image::load(&bytes).map(|i| i.entry()));
        }
    }
}
