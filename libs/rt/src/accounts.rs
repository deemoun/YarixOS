//! Public catalog records. Password verifiers never appear here.
use crate::{abi::identity, fs};
use alloc::{format, string::String, vec::Vec};
pub struct Catalog(String);
impl Catalog {
    pub fn load() -> Self {
        Self(
            fs::raw::snapshot("accounts list")
                .ok()
                .and_then(|v| String::from_utf8(v).ok())
                .unwrap_or_else(|| String::from("m 1000 1001\n")),
        )
    }
    pub fn name(&self, id: u32, group: bool) -> Option<&str> {
        if group && id == 1001 {
            return Some("users");
        }
        identity::account(id).or_else(|| {
            self.0.lines().find_map(|line| {
                let mut w = line.split_whitespace();
                let t = w.next()?;
                if (t == "u" || group && t == "g") && w.next()?.parse::<u32>().ok()? == id {
                    w.next()
                } else {
                    None
                }
            })
        })
    }
    pub fn id(&self, s: &str, group: bool) -> Option<u32> {
        if group && s == "users" {
            return Some(1001);
        }
        identity::parse(s).or_else(|| {
            self.0.lines().find_map(|line| {
                let mut w = line.split_whitespace();
                let t = w.next()?;
                let n = w.next()?;
                if (t == "u" || group && t == "g") && w.next()? == s {
                    n.parse().ok()
                } else {
                    None
                }
            })
        })
    }
    pub fn groups(&self, id: u32) -> Vec<u32> {
        let prefix = format!("m {id} ");
        self.0
            .lines()
            .filter_map(|s| s.strip_prefix(&prefix)?.parse().ok())
            .collect()
    }
    pub fn sudo(&self, id: u32) -> bool {
        let key = format!("s {id}");
        self.0.lines().any(|s| s == key)
    }
    pub fn home(&self, id: u32) -> String {
        match id {
            1000 => String::from("/data"),
            1002..=65533 => format!("/data/users/{}", self.name(id, false).unwrap_or("")),
            _ => String::from("/"),
        }
    }
}
pub fn access(path: &str, m: &fs::Metadata) -> crate::Result<u32> {
    let absolute = crate::env::absolute(path);
    if absolute.starts_with("/data/") && !absolute.contains(char::is_whitespace) {
        let out = fs::raw::snapshot(&format!("accounts access {absolute}"))?;
        return Ok(u32::from(*out.first().ok_or(crate::Error::INVALID)?) & if m.read_only() { 5 } else { 7 });
    }
    m.access_bits()
}
