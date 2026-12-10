//! Plain reading view for Markdown documents. Fenced code is kept verbatim.
use alloc::string::String;
use core::fmt::Write;
pub fn render(source: &str) -> String {
    let mut out = String::new();
    let mut fence = None;
    for line in source.lines() {
        let body = line.trim_start();
        let marker = body.chars().next().filter(|c| matches!(c, '`' | '~'));
        let run = marker.map_or(0, |m| body.bytes().take_while(|c| *c == m as u8).count());
        if let Some((ch, n)) = fence {
            if marker == Some(ch) && run >= n && body[run..].trim().is_empty() {
                fence = None
            } else {
                out.push_str("    ");
                out.push_str(line);
                out.push('\n')
            }
            continue;
        }
        if run >= 3 {
            fence = Some((marker.unwrap(), run));
            continue;
        }
        let heading = body.bytes().take_while(|c| *c == b'#').count();
        if (1..=6).contains(&heading) && body[heading..].starts_with(' ') {
            let title = body[heading..].trim();
            out.push_str(title);
            out.push('\n');
            for _ in title.chars().take(80) {
                out.push(if heading == 1 { '═' } else { '─' })
            }
            out.push('\n');
            continue;
        }
        let mut text = line;
        for (prefix, lead) in [
            ("- [x] ", "☑ "),
            ("- [ ] ", "☐ "),
            ("- ", "• "),
            ("* ", "• "),
            ("+ ", "• "),
            ("> ", "│ "),
        ] {
            if let Some(rest) = body.strip_prefix(prefix) {
                out.push_str(&line[..line.len() - body.len()]);
                out.push_str(lead);
                text = rest;
                break;
            }
        }
        // Consume complete inline spans. Unmatched punctuation stays visible.
        while !text.is_empty() {
            if let Some(rest) = text.strip_prefix('[')
                && let Some((label, dest)) = rest.split_once("](")
                && !label.contains('[')
                && let Some((url, tail)) = dest.split_once(')')
            {
                let _ = write!(out, "{label} ({url})");
                text = tail;
                continue;
            }
            let mut matched = false;
            for delimiter in ["**", "__", "`", "*"] {
                if let Some(rest) = text.strip_prefix(delimiter)
                    && let Some((content, tail)) = rest.split_once(delimiter)
                    && !content.is_empty()
                {
                    out.push_str(content);
                    text = tail;
                    matched = true;
                    break;
                }
            }
            if !matched {
                let ch = text.chars().next().unwrap();
                out.push(ch);
                text = &text[ch.len_utf8()..]
            }
        }
        out.push('\n')
    }
    out
}

#[cfg(test)]
mod tests {
    use super::render;
    #[test]
    fn reading_view_preserves_code_and_links() {
        let text =
            "# Notes\n- [x] **done**\n> [Yarix](https://example.test)\n```rust\n*literal*\n```";
        assert_eq!(
            render(text),
            "Notes\n═════\n☑ done\n│ Yarix (https://example.test)\n    *literal*\n"
        );
    }
    #[test]
    fn unmatched_markup_and_unicode_survive() {
        assert_eq!(render("Привет *incomplete"), "Привет *incomplete\n");
    }
}
