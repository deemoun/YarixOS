//! Mirror serial bytes without retaining normal console input or output.
use std::io::{Read, Write};
const START: &[u8] = b"!!! KERNEL PANIC on cpu";
const END: &[u8] = b"VIBEOS-PANIC";
const MAX: usize = 16384;

pub fn mirror(mut input: impl Read, mut output: impl Write, mut save: impl FnMut(&[u8])) {
    let mut buf = [0; 4096];
    let mut report = Vec::new();
    let mut matched = 0;
    while let Ok(n) = input.read(&mut buf) {
        if n == 0 {
            break;
        }
        let _ = output.write_all(&buf[..n]);
        let _ = output.flush();
        for &b in &buf[..n] {
            if report.is_empty() {
                if b == START[matched] {
                    matched += 1;
                    if matched == START.len() {
                        report.extend_from_slice(START);
                        matched = 0;
                    }
                } else {
                    matched = usize::from(b == START[0]);
                }
            } else {
                report.push(b);
                if report.ends_with(END) || report.len() == MAX {
                    save(&report);
                    report.clear();
                }
            }
        }
    }
    if !report.is_empty() {
        save(&report);
    }
}

pub fn capture(input: std::process::ChildStdout) {
    mirror(input, std::io::stdout(), |report| {
        let dir = crate::root().join("target/panics");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let path = dir.join(format!("arm64-{stamp}.log"));
        match std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&path, report)) {
            Ok(()) => eprintln!("xtask: panic report {}", path.display()),
            Err(e) => eprintln!("xtask: saving panic report: {e}"),
        }
    });
}

#[test]
fn serial_boundaries() {
    let mut bytes = vec![b'x'; 4094];
    bytes.extend_from_slice(b"!!! KERNEL PANIC on cpu2\n#00 0x1234\nVIBEOS-PANIC\nother");
    let mut echoed = Vec::new();
    let mut reports = Vec::new();
    mirror(&bytes[..], &mut echoed, |r| reports.push(r.to_vec()));
    assert_eq!(echoed, bytes);
    assert_eq!(
        reports,
        [b"!!! KERNEL PANIC on cpu2\n#00 0x1234\nVIBEOS-PANIC".to_vec()]
    );
}
