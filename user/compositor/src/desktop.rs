//! Convert the user's desktop link records to shell icons.
use alloc::vec::Vec;
use vibe_rt::{
    desktop::{self, Kind},
    fs,
};
use vibe_ui::Icon;
use vibe_wm::AppEntry;

pub fn links(apps: &[AppEntry]) -> Vec<AppEntry> {
    let mut links = Vec::new();
    if let Ok(entries) = fs::read_dir(desktop::DIRECTORY) {
        for entry in entries.flatten() {
            let Some(label) = entry.name.strip_suffix(desktop::SUFFIX) else {
                continue;
            };
            if entry.is_dir() || label.is_empty() {
                continue;
            }
            let path = fs::path::join(desktop::DIRECTORY, &entry.name);
            if let Ok((kind, target)) = desktop::read(&path) {
                let icon = match kind {
                    Kind::Folder => Icon::Folder,
                    Kind::Bundle => vibe_rt::bundle::Bundle::load(&target)
                        .ok()
                        .and_then(|bundle| Icon::from_name(&bundle.icon))
                        .unwrap_or(Icon::Grid),
                    Kind::Program => apps.iter().find(|app| app.command == target)
                        .map_or(Icon::Terminal, |app| app.icon),
                    Kind::Text | Kind::Html => Icon::FileText,
                    Kind::Reveal => Icon::File,
                };
                links.push(AppEntry::new(label, icon, &path));
            }
        }
    }
    links.sort_by(|a, b| a.name.cmp(&b.name));
    links
}
