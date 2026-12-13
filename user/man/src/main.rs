//! Offline manuals for native commands and shell builtins.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{format, vec::Vec};
use core::fmt::Write;
use yarixos_rt::{cli::Io, fs, process};
yarixos_rt::entry!(main);

const USAGE: &str = "man [1] NAME...   man -k TERM...   man -f NAME...   man --list";
struct Entry<'a> {
    name: &'a str,
    stem: &'a str,
    summary: &'a str,
}
impl Entry<'_> {
    fn brief(&self, io: &mut Io) {
        let _ = writeln!(io.out, "{}(1) — {}", self.name, self.summary);
    }
}

fn main() -> i32 {
    let mut io = Io::take();
    let args: Vec<_> = process::args().skip(1).collect();
    if matches!(args.as_slice(), ["--help"] | ["-h"]) {
        let _ = writeln!(io.out, "{USAGE}");
        return 0;
    }
    let index = match fs::read_to_string("/share/man/index") {
        Ok(s) => s,
        Err(e) => {
            let _ = writeln!(io.err(), "man: cannot read manual index ({e})");
            return 1;
        }
    };
    let entries: Vec<_> = index
        .lines()
        .filter_map(|line| {
            let mut row = line.splitn(3, '\t');
            Some(Entry {
                name: row.next()?,
                stem: row.next()?,
                summary: row.next()?,
            })
        })
        .collect();
    let names = match args.as_slice() {
        ["--list"] | ["-l"] => {
            for e in &entries {
                e.brief(&mut io);
            }
            return 0;
        }
        ["-k", terms @ ..] if !terms.is_empty() => {
            let words: Vec<_> = terms
                .iter()
                .flat_map(|t| t.split_whitespace())
                .map(str::to_lowercase)
                .collect();
            if words.is_empty() {
                return 2;
            }
            let mut found = false;
            for e in &entries {
                let line = format!("{} {}", e.name, e.summary).to_lowercase();
                if words.iter().all(|w| line.contains(w.as_str())) {
                    found = true;
                    e.brief(&mut io);
                }
            }
            if !found {
                let _ = writeln!(io.err(), "man: no matching commands");
                return 1;
            }
            return 0;
        }
        ["1" | "-f" | "--", names @ ..] if !names.is_empty() => names,
        [first, ..] if !first.starts_with('-') && *first != "1" => args.as_slice(),
        _ => {
            let _ = writeln!(io.err(), "Usage: {USAGE}");
            return 2;
        }
    };
    let mut status = 0;
    for name in names {
        let name = name.strip_prefix("/bin/").unwrap_or(name);
        let Some(entry) = entries.iter().find(|e| e.name == name) else {
            let _ = writeln!(io.err(), "man: no manual entry for {name}. Try man -k WORD.");
            status = 1;
            continue;
        };
        if args[0] == "-f" {
            entry.brief(&mut io);
            continue;
        }
        match fs::read(&format!("/share/man/man1/{}.1", entry.stem)) {
            Ok(page) => {
                io.out.write_bytes(&page);
                io.out.write_bytes(b"\n");
            }
            Err(e) => {
                let _ = writeln!(io.err(), "man: {name}: {e}");
                status = 1;
            }
        }
    }
    status
}
