//! Offline full-text search over the same installed HTML files displayed by Help.
use alloc::{format, string::String, vec::Vec};
use yarixos_webclient::Document;

pub const HOME: &str = "file:///help/index.html";
pub const SEARCH: &str = "help-search:";

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn results(query: &str) -> Result<Document, String> {
    let terms = query.to_lowercase();
    let mut html = format!("<h1>Search results</h1><p>{}</p>", escape(query));
    let entries = yarixos_rt::fs::read_dir("/help").map_err(|e| format!("Opening manuals: {e:?}"))?;
    let mut matches = Vec::new();
    for item in entries {
        let entry = item.map_err(|e| format!("Reading manuals: {e:?}"))?;
        if !entry.is_file() || !entry.name.ends_with(".html") || entry.name == "index.html" {
            continue;
        }
        let url = format!("file:///help/{}", entry.name);
        let doc = yarixos_webclient::document(&url)?;
        let page = yarixos_html::extract(
            yarixos_html::Kind::Html,
            &doc.body,
            Default::default(),
            Some("utf-8"),
        );
        let title = page.title.as_deref().unwrap_or(&entry.name);
        let searchable = format!("{title} {}", page.text).to_lowercase();
        if terms
            .split_whitespace()
            .all(|word| searchable.contains(word))
        {
            let command = entry
                .name
                .strip_prefix("cmd-")
                .and_then(|s| s.strip_suffix(".html"));
            let rank = if command == Some(terms.trim()) {
                0
            } else if title.to_lowercase().contains(terms.trim()) {
                1
            } else {
                2
            };
            matches.push((rank, String::from(title), entry.name));
        }
    }
    matches.sort();
    let matched = !matches.is_empty();
    for (_, title, name) in matches {
        html.push_str(&format!(
            "<p><a href=\"{}\">{}</a></p>",
            escape(&name),
            escape(&title)
        ));
    }
    if !matched {
        html.push_str(
            "<p>No matching manuals. Try a shorter term, such as grep, file or Calculator.</p>",
        );
    }
    Ok(Document {
        url: HOME.into(),
        status: None,
        requests: String::new(),
        body: html.into_bytes(),
    })
}
