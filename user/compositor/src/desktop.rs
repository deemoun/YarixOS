//! Convert the user's desktop link records to shell icons.
use alloc::vec::Vec;
use yarixos_rt::{
    desktop::{self, Kind},
    fs,
};
use yarixos_ui::Icon;
use yarixos_wm::AppEntry;

pub fn links(apps: &[AppEntry]) -> Vec<AppEntry> {
    let mut links = Vec::new();
    if let Ok(entries) = fs::read_dir(desktop::DIRECTORY) {
        for entry in entries.flatten() {
            let path = fs::path::join(desktop::DIRECTORY, &entry.name);
            if !entry.is_dir() && let Some(label) = entry.name.strip_suffix(desktop::SUFFIX)
                && let Ok((kind, target)) = desktop::read(&path) {
                let icon = match kind {
                    Kind::Folder => Icon::Folder,
                    Kind::Bundle => yarixos_rt::bundle::Bundle::load(&target)
                        .ok()
                        .and_then(|bundle| Icon::from_name(&bundle.icon))
                        .unwrap_or(Icon::Grid),
                    Kind::Program => apps.iter().find(|app| app.command == target)
                        .map_or(Icon::Terminal, |app| app.icon),
                    Kind::Text | Kind::Html => Icon::FileText,
                    Kind::Reveal => Icon::File,
                };
                links.push(AppEntry::new(label, icon, &path));
            } else {
                let icon = if entry.is_dir() { Icon::Folder } else { Icon::File };
                links.push(AppEntry::new(&entry.name, icon, &path));
            }
        }
    }
    links.push(AppEntry::new("DOSBox Pure", Icon::Terminal, "/Applications/DOSBox.app"));
    if let Some(editor) = apps.iter().find(|app| app.command == "/Applications/FeatherPad.app") {
        links.push(AppEntry::new("FeatherPad", editor.icon, &editor.command));
    }
    for (path,stats) in fs::media_volumes() {
        let label=alloc::format!("{} ({})",stats.name,fs::path::file_name(&path));
        links.push(AppEntry::new(&label,Icon::Drive,&path));
    }
    links.sort_by(|a, b| a.name.cmp(&b.name));
    links
}

pub fn open(path: &str) -> yarixos_rt::Result<yarixos_rt::process::Process> {
    if fs::metadata(path)?.is_dir() {
        if path.ends_with(".app") { return Kind::Bundle.open(path); }
        return Kind::Folder.open(path);
    }
    if path.ends_with(desktop::SUFFIX) && let Ok((kind, target)) = desktop::read(path) {
        return kind.open(&target);
    }
    let lower = path.to_ascii_lowercase();
    if [".com", ".exe", ".bat"].iter().any(|ext| lower.ends_with(ext)) {
        return yarixos_rt::launch::open_with("com.yarixos.dosbox", path);
    }
    if lower.ends_with(".apk") {
        return yarixos_rt::process::Command::new("/bin/apk").args(["inspect", "--gui", "--", path]).spawn();
    }
    if lower.ends_with(".html") || lower.ends_with(".htm") { return Kind::Html.open(path); }
    if [".txt", ".md", ".rs", ".json", ".xml", ".log", ".sh", ".toml", ".smali"].iter().any(|ext| lower.ends_with(ext)) {
        return Kind::Text.open(path);
    }
    Kind::Reveal.open(path)
}
