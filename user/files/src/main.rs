//! files: the vibeOS file manager.
//!
//! Browse the system image (`/`) and the data disk (`/data`, home folder `/data/home`),
//! open programs and text files, create, rename, copy, move and delete — with directory
//! loading and long operations on worker threads so the window never freezes.
//!
//! `files [PATH]` opens PATH (a folder, or a file shown selected in its folder).
//!
//! Layout: `lib.rs` holds the host-tested pure logic (`files_core`); `app` the state and
//! messages; `view` the widget tree; `jobs` / `ops` the worker threads; `places` the
//! sidebar; `errors` the human messages.

#![no_std]
#![no_main]

extern crate alloc;

mod app;
mod errors;
mod jobs;
mod ops;
mod places;
mod view;

use alloc::string::String;

use yarixos_app::WindowOptions;
use yarixos_ui::Icon;

yarixos_rt::entry!(main);

fn main() -> i32 {
    let mut args = yarixos_rt::process::args().skip(1);
    let first = args.next();
    let desktop = yarixos_rt::desktop::DIRECTORY;
    let (start, action) = match first {
        Some("--desktop-paste") => {
            let dir = args.next().unwrap_or(desktop);
            if !yarixos_rt::fs::metadata(dir).is_ok_and(|m| m.is_dir()) {
                return 1;
            }
            (Some(String::from(dir)), Some(app::DesktopAction::Paste))
        }
        Some("--desktop-delete") => {
            let Some(path) = args.next() else { return 1 };
            if yarixos_rt::fs::path::parent(path) != Some(desktop)
                || matches!(yarixos_rt::fs::path::file_name(path), "" | "." | "..")
            {
                return 1;
            }
            (
                Some(String::from(desktop)),
                Some(app::DesktopAction::Delete(String::from(path))),
            )
        }
        path => (path.filter(|p| !p.is_empty()).map(String::from), None),
    };
    let home = places::ensure_home();
    yarixos_app::run(
        WindowOptions::new("Files", 900, 580)
            .open_functions()
            .app("Files", Icon::Folder)
            .min_size(480, 320),
        move |ui, cx| app::Files::new(ui, cx, start, home, action),
    )
}
