//! Build terminal pages from the same small HTML vocabulary used by desktop Help.
use std::collections::{BTreeMap, BTreeSet};
#[path = "../../user/sh/src/names.rs"]
mod builtins;

fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for ch in text.chars() {
        match ch {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&amp;", "&")
}

fn render(name: &str, html: &str) -> Result<(String, String), String> {
    let mut page = String::new();
    let mut summary = None;
    let mut rest = html;
    while let Some((_, part)) = rest.split_once('<') {
        let Some((tag, body)) = part.split_once('>') else {
            break;
        };
        rest = body;
        if !matches!(tag, "h1" | "h2" | "p" | "pre") {
            continue;
        }
        let (raw, next) = body
            .split_once(&format!("</{tag}>"))
            .ok_or_else(|| format!("Unclosed {tag} in man {name}"))?;
        rest = next;
        if raw.contains("href=\"index.html\"") || raw.contains("href=\"commands.html\"") {
            continue;
        }
        let text = plain(raw);
        let text = text.trim();
        match tag {
            "h1" => {
                let desc = text.split_once(" — ").map_or(text, |(_, s)| s);
                summary = Some(desc.to_string());
                page.push_str(&format!("{name}(1) — {desc}\n\n"));
            }
            "h2" => page.push_str(&format!("{}\n", text.to_uppercase())),
            "pre" => {
                for line in text.lines() {
                    page.push_str(&format!("    {line}\n"));
                }
                page.push('\n');
            }
            _ => {
                let mut col = 0;
                for word in text.split_whitespace() {
                    let n = word.chars().count();
                    if col > 0 && col + 1 + n > 76 {
                        page.push('\n');
                        col = 0;
                    }
                    if col > 0 {
                        page.push(' ');
                        col += 1;
                    }
                    page.push_str(word);
                    col += n;
                }
                page.push_str("\n\n");
            }
        }
    }
    if !page.contains("\nSYNTAX\n    ") {
        return Err(format!("Missing syntax for {name}"));
    }
    Ok((
        summary.ok_or_else(|| format!("Missing heading for {name}"))?,
        page,
    ))
}

pub fn install(files: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    let mut names: BTreeSet<_> = builtins::NAMES.iter().copied().collect();
    names.extend(files.iter().filter_map(|(p, _)| p.strip_prefix("bin/")));
    let help: BTreeMap<_, _> = files
        .iter()
        .filter_map(|(p, bytes)| Some((p.strip_prefix("help/")?, bytes)))
        .collect();
    let mut added = Vec::new();
    let mut index = String::new();
    for name in names {
        let stem = match name {
            "." => "dot",
            ":" => "colon",
            "[" => "bracket",
            _ => name,
        };
        let key = format!("cmd-{stem}.html");
        let html = help
            .get(key.as_str())
            .ok_or_else(|| format!("Missing manual assets/help/{key}"))?;
        let (summary, page) = render(name, std::str::from_utf8(html).map_err(|e| e.to_string())?)?;
        index.push_str(&format!("{name}\t{stem}\t{summary}\n"));
        added.push((format!("share/man/man1/{stem}.1"), page.into_bytes()));
    }
    files.extend(added);
    files.push(("share/man/index".into(), index.into_bytes()));
    Ok(())
}
