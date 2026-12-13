use crate::Shell;
use alloc::{format, string::String};
use yarixos_rt::{abi::identity::*, fs};
fn name(catalog: &yarixos_rt::accounts::Catalog, id: u32, group: bool) -> String {
    if group && id == 1001 {
        return String::from("users");
    }
    catalog
        .name(id, group)
        .map(String::from)
        .unwrap_or_else(|| format!("{id}"))
}
pub fn long(catalog: &yarixos_rt::accounts::Catalog, meta: Option<fs::Metadata>) -> String {
    let Some(m) = meta else {
        return String::from("????????? ? ? ?");
    };
    let mut bits = String::new();
    for (i, c) in "rwxrwxrwx".chars().enumerate() {
        let set = m.mode & (256 >> i) != 0;
        bits.push(match i {
            5 if m.mode & 0o2000 != 0 => {
                if set {
                    's'
                } else {
                    'S'
                }
            }
            8 if m.mode & 0o1000 != 0 => {
                if set {
                    't'
                } else {
                    'T'
                }
            }
            _ if set => c,
            _ => '-',
        });
    }
    format!(
        "{bits} {} {} {}",
        m.nlink,
        name(catalog, m.uid, false),
        name(catalog, m.gid, true)
    )
}
impl Shell {
    pub fn identity_command(&mut self, cmd: &str, args: &[&str]) {
        if cmd == "umask" {
            let val = match args {
                [] => KEEP,
                [s] => u64::from_str_radix(s, 8).unwrap_or(512),
                _ => 512,
            };
            if val > 511 && !args.is_empty() {
                return err!(self, "umask: expected 000..777\n");
            }
            match fs::raw::identity(MASK, val, 0) {
                Ok(old) if args.is_empty() => out!(self, "{:04o}\n", old),
                Ok(_) => {}
                Err(e) => err!(self, "umask: {}\n", e),
            }
            return;
        }
        if matches!(cmd, "chown" | "chgrp") {
            let [spec, paths @ ..] = args else {
                return err!(self, "{}: expected owner and path\n", cmd);
            };
            let (u, g) = if cmd == "chgrp" {
                ("", *spec)
            } else {
                spec.split_once(':').unwrap_or((spec, ""))
            };
            let catalog = yarixos_rt::accounts::Catalog::load();
            let uid = catalog.id(u, false);
            let gid = if g == "users" { Some(1001) } else { catalog.id(g, true) };
            if paths.is_empty()
                || (!u.is_empty() && uid.is_none())
                || (!g.is_empty() && gid.is_none())
                || (uid.is_none() && gid.is_none())
            {
                return err!(self, "{}: invalid owner, group or path\n", cmd);
            }
            for path in paths {
                if let Err(e) = fs::raw::chown(&self.abs(path), uid, gid) {
                    err!(self, "{}: {}: {}\n", cmd, path, e)
                }
            }
            return;
        }
        let (opt, rest) = match args {
            [o, r @ ..] if cmd == "id" && o.starts_with('-') => (*o, r),
            _ => ("", args),
        };
        let catalog = yarixos_rt::accounts::Catalog::load();
        let uid = match rest {
            [] => fs::raw::identity(UID, 0, 0).ok().map(|v| v as u32),
            [s] if cmd != "whoami" => catalog.id(s, false).filter(|v| catalog.name(*v, false).is_some()),
            _ => None,
        };
        let Some(uid) = uid else {
            return err!(self, "{}: invalid account or arguments\n", cmd);
        };
        let user = name(&catalog, uid, false);
        let mut names = String::new();
        let mut ids = String::new();
        let mut details = String::new();
        for gid in catalog.groups(uid) {
            let n = catalog.name(gid, true).unwrap_or("?");
            names.push_str(&format!(" {n}"));
            ids.push_str(&format!(" {gid}"));
            details.push_str(&format!(",{gid}({n})"));
        }
        match (cmd, opt) {
            ("whoami", _) | (_, "-un" | "-gn" | "-nu" | "-ng") => out!(self, "{}\n", user),
            ("groups", _) => out!(self, "{}{}\n", user, names),
            (_, "-u" | "-g") => out!(self, "{}\n", uid),
            (_, "-G") => out!(self, "{}{}\n", uid, ids),
            (_, "") => out!(
                self,
                "uid={0}({1}) gid={0}({1}) groups={0}({1}){2}\n",
                uid,
                user,
                details
            ),
            _ => err!(self, "id: invalid option\n"),
        }
    }
}
