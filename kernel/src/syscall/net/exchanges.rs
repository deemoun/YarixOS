//! Volatile, capability-gated HTTP client inspection.
use super::*;
use crate::sync::SpinLock;
use alloc::{collections::VecDeque, string::String};
use core::fmt::Write;

struct Exchange {
    id: u64,
    pid: u64,
    label: String,
    data: [Vec<u8>; 2],
    truncated: [bool; 2],
}
struct Store {
    on: bool,
    next: u64,
    rows: VecDeque<Exchange>,
}
static STORE: SpinLock<Store> = SpinLock::new(Store {
    on: false,
    next: 1,
    rows: VecDeque::new(),
});
const LIMIT: usize = 1024 * 1024;

pub(super) fn call(a: &[u64; 6]) -> SysResult {
    let [op, id, arg, ptr, size, auth] = *a;
    let pid = proc::current().pid() as u64;
    let size = size as usize;
    if op >= 2 {
        proc::current().get::<Resource>(hv(auth)?, rights::PACKET_INSPECT)?;
    }
    match op {
        0 => {
            if !STORE.lock().on {
                return Ok(0);
            }
            if size > 192 {
                return Err(Error::INVALID);
            }
            let mut label = [0; 192];
            copy_from_user(&mut label[..size], ptr as usize)?;
            let label = core::str::from_utf8(&label[..size]).map_err(|_| Error::INVALID)?;
            if label.chars().any(char::is_control) {
                return Err(Error::INVALID);
            }
            let mut s = STORE.lock();
            if !s.on {
                return Ok(0);
            }
            if s.rows.len() == 8 {
                s.rows.pop_back();
            }
            let id = s.next;
            s.next += 1;
            s.rows.push_front(Exchange {
                id,
                pid,
                label: label.into(),
                data: Default::default(),
                truncated: [false; 2],
            });
            Ok(id)
        }
        1 => {
            if size > 16384 || arg > 1 {
                return Err(Error::INVALID);
            }
            let mut bytes = buffer(size)?;
            copy_from_user(&mut bytes, ptr as usize)?;
            let mut s = STORE.lock();
            let r = s
                .rows
                .iter_mut()
                .find(|r| r.id == id && r.pid == pid)
                .ok_or(Error::NOT_FOUND)?;
            let data = &mut r.data[arg as usize];
            let n = size.min(LIMIT - data.len());
            data.try_reserve(n).map_err(|_| Error::NO_MEMORY)?;
            data.extend_from_slice(&bytes[..n]);
            r.truncated[arg as usize] |= n != size;
            Ok(n as u64)
        }
        2 => {
            let mut s = STORE.lock();
            s.on = arg != 0;
            if !s.on {
                s.rows.clear();
            }
            Ok(0)
        }
        3 => {
            let mut text = String::new();
            {
                let s = STORE.lock();
                writeln!(text, "{}", s.on as u8).unwrap();
                for r in &s.rows {
                    writeln!(
                        text,
                        "#{}  PID {}  {}  [{} / {} B]{}",
                        r.id,
                        r.pid,
                        r.label,
                        r.data[0].len(),
                        r.data[1].len(),
                        if r.truncated.contains(&true) {
                            " (capture limit reached)"
                        } else {
                            ""
                        }
                    )
                    .unwrap();
                }
            }
            if text.len() > size {
                return Err(Error::BUFFER_TOO_SMALL);
            }
            copy_to_user(ptr as usize, text.as_bytes())?;
            Ok(text.len() as u64)
        }
        6 => Ok(STORE.lock().on as u64),
        4 | 5 => {
            let bytes = {
                let s = STORE.lock();
                let r = s.rows.iter().find(|r| r.id == id).ok_or(Error::NOT_FOUND)?;
                let data = &r.data[(op - 4) as usize];
                let rest = data.get(arg as usize..).unwrap_or_default();
                rest[..rest.len().min(size).min(4096)].to_vec()
            };
            copy_to_user(ptr as usize, &bytes)?;
            Ok(bytes.len() as u64)
        }
        _ => Err(Error::INVALID),
    }
}
