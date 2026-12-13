//! Volume-local account catalog and named access rules. The protected catalog is
//! replaced atomically and follows the root through snapshot rollback.
use crate::{BlockDevice, Error, Fs, Ino, Kind, Result};
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt::Write;
const DB: &str = "/.secrets/.accounts";
const BASE: &str = "u 0 root\nu 100 system\nu 1000 user\nu 65534 nobody\ng 1001 users\nm 1000 1001\n";
fn valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 30
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-')
}
fn find(db: &str, name: &str, group: bool) -> Result<u32> {
    db.lines()
        .find_map(|l| {
            let mut w = l.split_whitespace();
            let t = w.next()?;
            let id = w.next()?;
            let n = w.next()?;
            ((t == "u" || group && t == "g") && (n == name || id == name))
                .then(|| id.parse().ok())
                .flatten()
        })
        .ok_or(Error::NotFound)
}
fn member(db: &str, uid: u32, gid: u32) -> bool {
    uid == gid
        || db.lines().any(|l| {
            let mut w = l.split_whitespace();
            w.next() == Some("m")
                && w.next().and_then(|n| n.parse().ok()) == Some(uid)
                && w.next().and_then(|n| n.parse().ok()) == Some(gid)
        })
}
fn remove(db: &mut String, key: &str) {
    *db = db
        .lines()
        .filter(|l| *l != key && !l.strip_prefix(key).is_some_and(|s| s.starts_with(' ')))
        .map(|s| format!("{s}\n"))
        .collect()
}
impl<D: BlockDevice> Fs<D> {
    pub(crate) fn accounts(&self) -> &str {
        self.policy.as_deref().unwrap_or(BASE)
    }
    pub(crate) fn member(&self, u: u32, g: u32) -> bool {
        member(self.accounts(), u, g)
    }
    pub(crate) fn load_policy(&mut self) -> Result<()> {
        let prev = self.actor.take();
        let data = self.read_file(DB);
        self.actor = prev;
        self.policy = match data {
            Err(Error::NotFound) => None,
            Ok(v) => Some(String::from_utf8(v).map_err(|_| Error::Corrupt)?),
            Err(e) => return Err(e),
        };
        Ok(())
    }
    pub(crate) fn acl_bits(&self, ino: Ino, u: u32, group: u32, mode: u16) -> u16 {
        let mask = (mode >> 3) & 7;
        let mut matched = self.member(u, group).then_some(mask);
        if let Some(db) = &self.policy {
            for l in db.lines().filter(|s| s.starts_with("a ")) {
                let mut w = l.split_whitespace().skip(1);
                if w.next().and_then(|v| v.parse().ok()) != Some(ino) {
                    continue;
                }
                let kind = w.next();
                let Some(id) = w.next().and_then(|v| v.parse::<u32>().ok()) else {
                    continue;
                };
                let bits = w.next().and_then(|v| v.parse::<u16>().ok()).unwrap_or(0) & mask;
                if kind == Some("u") && id == u {
                    return bits;
                }
                if kind == Some("g") && self.member(u, id) {
                    matched = Some(matched.unwrap_or(0) | bits)
                }
            }
        }
        matched.unwrap_or(mode & 7)
    }
    fn save_policy(&mut self, db: String) -> Result<()> {
        if db.len() > 32768 {
            return Err(Error::FileTooLarge);
        }
        self.as_user(1000, |fs| fs.mkdir_all("/.secrets"))?;
        self.as_user(0, |fs| {
            let tmp = "/.secrets/.accounts.tmp";
            let i = fs.write_file(tmp, db.as_bytes())?;
            fs.set_mode(i, 0o600)?;
            fs.security = true;
            fs.rename_path(tmp, DB)?;
            fs.policy = Some(db);
            fs.sync()
        })
    }
    pub(crate) fn manage(&mut self, request: &str) -> Result<Vec<u8>> {
        let mut db = self.accounts().to_string();
        let actor = self.actor.unwrap_or(0);
        let args: Vec<_> = request.split_whitespace().collect();
        let mut out = String::new();
        match args.as_slice() {
            ["list"] => {
                return Ok(db
                    .lines()
                    .filter(|l| !l.starts_with("x ") && !l.starts_with("a "))
                    .map(|l| format!("{l}\n"))
                    .collect::<String>()
                    .into_bytes());
            }
            ["access", path] => {
                let i = self.resolve(crate::storage::volume_path(path)?)?;
                let mut mode = 0;
                for b in [1, 2, 4] {
                    if self.access(i, b).is_ok() {
                        mode |= b;
                    }
                }
                return Ok(alloc::vec![mode as u8]);
            }
            [op @ ("getfacl" | "setfacl" | "getfattr" | "setfattr"), rest @ ..] => {
                let (path, params) = rest.split_last().ok_or(Error::Invalid)?;
                let i = self.resolve(crate::storage::volume_path(path)?)?;
                let node = self.inode(i)?;
                let prefix = if op.ends_with("acl") { "a" } else { "x" };
                if op.starts_with("get") {
                    if *op == "getfattr" {
                        self.access(i, 4)?;
                    } else {
                        let _ = writeln!(out, "owner {} group {} mode {:04o}", node.uid, node.gid, node.mode);
                    }
                    for l in db.lines() {
                        if let Some(value) = l.strip_prefix(&format!("{prefix} {i} ")) {
                            let _ = writeln!(out, "{value}");
                        }
                    }
                    return Ok(out.into_bytes());
                }
                self.require_owner(&node)?;
                match (*op, params) {
                    ("setfacl", ["-m", spec]) | ("setfacl", ["-x", spec]) => {
                        let mut fields = spec.split(':');
                        let k = fields.next().unwrap_or("");
                        if !matches!(k, "u" | "g") {
                            return Err(Error::Invalid);
                        }
                        let id = find(&db, fields.next().ok_or(Error::Invalid)?, k == "g")?;
                        let key = format!("a {i} {k} {id}");
                        remove(&mut db, &key);
                        if params[0] == "-m" {
                            let bits = fields.next().ok_or(Error::Invalid)?;
                            let mut n = 0;
                            for c in bits.bytes() {
                                n |= match c {
                                    b'r' => 4,
                                    b'w' => 2,
                                    b'x' => 1,
                                    b'-' => 0,
                                    _ => return Err(Error::Invalid),
                                }
                            }
                            if bits.is_empty() || fields.next().is_some() {
                                return Err(Error::Invalid);
                            }
                            let _ = writeln!(db, "{key} {n}");
                        }
                    }
                    ("setfattr", ["-n", name, "-v", val])
                        if name.starts_with("user.") && valid(&name[5..]) && val.len() <= 256 =>
                    {
                        let key = format!("x {i} {name}");
                        remove(&mut db, &key);
                        let _ = writeln!(db, "{key} {val}");
                    }
                    ("setfattr", ["-x", name]) => remove(&mut db, &format!("x {i} {name}")),
                    _ => return Err(Error::Invalid),
                }
            }
            _ if actor != 0 => return Err(Error::Access),
            [op @ ("useradd" | "groupadd"), name] if valid(name) => {
                if find(&db, name, true).is_ok() {
                    return Err(Error::Exists);
                }
                let id = db
                    .lines()
                    .filter(|l| matches!(l.as_bytes().first(), Some(b'u' | b'g' | b'd')))
                    .filter_map(|l| l.split_whitespace().nth(1)?.parse::<u32>().ok())
                    .filter(|i| *i < 65534)
                    .max()
                    .unwrap_or(1001)
                    + 1;
                if id >= 65534 {
                    return Err(Error::Invalid);
                }
                let kind = if *op == "useradd" {
                    let parent = self.mkdir_all("/users")?;
                    if self.stat(parent)?.uid != 0 {
                        return Err(Error::Access);
                    }
                    let home = self.create_mode(parent, name, Kind::Dir, 0o700)?;
                    self.chown(home, Some(id), Some(id))?;
                    "u"
                } else {
                    "g"
                };
                let _ = writeln!(db, "{kind} {id} {name}");
            }
            [op @ ("userdel" | "groupdel"), name] => {
                let id = find(&db, name, *op == "groupdel")?;
                let t = if *op == "userdel" { "u" } else { "g" };
                if id < 1002 || id == 65534 || !db.contains(&format!("{t} {id} ")) {
                    return Err(Error::Access);
                }
                remove(&mut db, &format!("{t} {id}"));
                remove(&mut db, &format!("s {id}"));
                remove(&mut db, &format!("m {id}"));
                db = db
                    .lines()
                    .filter(|l| !(l.starts_with("m ") && l.ends_with(&format!(" {id}"))))
                    .map(|l| format!("{l}\n"))
                    .collect();
                let _ = writeln!(db, "d {id}");
            }
            ["usermod", opt, groups, name] if matches!(*opt, "-aG" | "-G") => {
                let id = find(&db, name, false)?;
                if *opt == "-G" {
                    remove(&mut db, &format!("m {id}"))
                }
                for group in groups.split(',') {
                    let gid = find(&db, group, true)?;
                    if !member(&db, id, gid) {
                        let _ = writeln!(db, "m {id} {gid}");
                    }
                }
            }
            ["autologin", v] if matches!(*v, "on" | "off") => {
                remove(&mut db, "login");
                if *v == "off" {
                    if self.read_file("/.secrets/.password-1000")?.len() != 48 {
                        return Err(Error::Access);
                    }
                    db.push_str("login required\n")
                }
            }
            ["sudoers", op, name] if matches!(*op, "allow" | "deny") => {
                let id = find(&db, name, false)?;
                remove(&mut db, &format!("s {id}"));
                if *op == "allow" {
                    let _ = writeln!(db, "s {id}");
                }
            }
            _ => return Err(Error::Invalid),
        }
        self.save_policy(db)?;
        Ok(out.into_bytes())
    }
}
