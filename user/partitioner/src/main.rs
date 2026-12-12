#![no_std]
#![no_main]
extern crate alloc;
mod backup;
mod formats;
mod image;
use alloc::{format, string::String, vec::Vec};
use image::{Spec, TYPES};
use yarix_sdk::{
    prelude::*,
    ui::{Align, Column, ListItem, PanelStyle, Tone, VecModel},
};
use yarixos_app::dialogs::{DialogMsg, Dialogs, FileDialog};
yarix_sdk::entry!(main);
#[derive(Clone)]
enum Msg {
    BackupKind(usize),
    BackupSelect(usize),
    BackupBrowse(bool),
    BackupPath(bool, Option<String>),
    Backup,
    BackupDone(image::Result<String>),
    Page(usize),
    Refresh,
    Inventory(Storage),
    Dialog(DialogMsg),
    Browse(bool),
    Path(Option<String>),
    Source(Option<String>),
    Kind(usize),
    Select(usize),
    Add,
    Remove,
    Create,
    Inspect,
    Done(image::Result<Vec<String>>),
}
impl From<DialogMsg> for Msg {
    fn from(m: DialogMsg) -> Self {
        Self::Dialog(m)
    }
}
struct AppState {
    dialogs: Dialogs<Msg>,
    cx: Context<Msg>,
    specs: Vec<Spec>,
    kind: usize,
    selected: Option<usize>,
    busy: bool,
    backup_page: WidgetId,
    backup_source: WidgetId,
    backup_dest: WidgetId,
    backup_status: WidgetId,
    backup_start: WidgetId,
    backup_mode: usize,
    backup_busy: bool,
    disk_ids: Vec<Option<u32>>,
    authority: Option<alloc::sync::Arc<yarixos_rt::Handle>>,
    current: WidgetId,
    planner: WidgetId,
    inventory: WidgetId,
    mounts: WidgetId,
    refresh: WidgetId,
    path: WidgetId,
    source: WidgetId,
    list: WidgetId,
    capacity: WidgetId,
    name: WidgetId,
    summary: WidgetId,
    status: WidgetId,
    add: WidgetId,
    remove: WidgetId,
    create: WidgetId,
    inspect: WidgetId,
    details: WidgetId,
}
impl AppState {
    fn build(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> Self {
        let n = WidgetId::NONE;
        let mut app = Self {
            dialogs: Dialogs::new(),
            cx: cx.clone(),
            specs: Vec::new(),
            kind: 0,
            selected: None,
            busy: false,
            backup_page: n,
            backup_source: n,
            backup_dest: n,
            backup_status: n,
            backup_start: n,
            backup_mode: 0,
            backup_busy: false,
            disk_ids: Vec::new(),
            authority: yarixos_rt::process::take_startup_handle_of_type(
                yarixos_rt::abi::obj::RESOURCE,
            )
            .map(alloc::sync::Arc::new),
            current: n,
            planner: n,
            inventory: n,
            mounts: n,
            refresh: n,
            path: n,
            source: n,
            list: n,
            capacity: n,
            name: n,
            summary: n,
            status: n,
            add: n,
            remove: n,
            create: n,
            inspect: n,
            details: n,
        };
        ui.build(|b| {
            b.column().fill().align_items(Align::Stretch).children(|b| {
                b.tabs(&["Current storage", "Disk image planner", "Backup"], 0)
                    .on_select(Msg::Page);
                app.current = b.column().fill().padding(14).spacing(10).children(|b| {
                    b.row().spacing(10).children(|b| {
                        b.heading("Disks and partitions").fill();
                        b.button("Refresh")
                            .on_click(Msg::Refresh)
                            .bind(&mut app.refresh);
                    });
                    b.list(VecModel::new())
                        .columns(alloc::vec![
                            Column::flex("Disk / partition", 2),
                            Column::flex("Type", 1),
                            Column::fixed("Capacity", 110)
                        ])
                        .header(true)
                        .fill()
                        .on_select(Msg::BackupSelect)
                        .script_id("inventory")
                        .bind(&mut app.inventory);
                    b.heading("Mounted volumes");
                    b.list(VecModel::new())
                        .columns(alloc::vec![
                            Column::flex("Mount point", 1),
                            Column::flex("Filesystem", 1),
                            Column::fixed("Available", 100),
                            Column::fixed("Capacity", 100),
                            Column::fixed("Access", 90)
                        ])
                        .header(true)
                        .fill()
                        .script_id("mounts")
                        .bind(&mut app.mounts);
                });
                app.backup_page=b.column().fill().padding(14).spacing(10).children(|b|{
                    b.heading("Disk backup");
                    b.label("Source disk (select in Current storage) or disk image");
                    b.row().spacing(8).children(|b|{
                        b.text_field("").fill().bind(&mut app.backup_source);
                        b.button("Browse images…").on_click(Msg::BackupBrowse(false));
                    });
                    b.dropdown(&backup::MODES,0).on_select(Msg::BackupKind);
                    b.label("Save backup to a new file");
                    b.row().spacing(8).children(|b|{
                        b.text_field("").fill().bind(&mut app.backup_dest);
                        b.button("Save as…").on_click(Msg::BackupBrowse(true));
                    });
                    b.button("Back up").on_click(Msg::Backup).bind(&mut app.backup_start);
                    b.label("").wrap().bind(&mut app.backup_status);
                    b.heading("Mount support");
                    b.label("yarix-fs mounts automatically at /data. Supported removable FAT32 volumes open read-only. exFAT, ext2, ext3 and Btrfs have no guest mount driver. Manual mount and unmount are unavailable.").wrap();
                });
                app.planner = b.row().fill().align_items(Align::Stretch).children(|b| {
                    b.column()
                        .width(208)
                        .style(PanelStyle::Sidebar)
                        .padding(12)
                        .spacing(10)
                        .children(|b| {
                            b.heading("Planned partitions");
                            b.list(VecModel { items: Vec::new() })
                                .fill()
                                .row_height(40)
                                .on_select(Msg::Select)
                                .bind(&mut app.list);
                            b.label("Empty layout").wrap().bind(&mut app.summary);
                            b.button("Remove selected")
                                .on_click(Msg::Remove)
                                .bind(&mut app.remove);
                        });
                    b.column().fill().padding(14).spacing(8).children(|b| {
                        b.row().spacing(8).children(|b| {
                            b.icon(Icon::Drive, 28).tone(Tone::Accent);
                            b.heading("Disk Partitioner");
                        });
                        b.label("Disk image path");
                        b.row().spacing(6).children(|b| {
                            b.text_field("/data/home/disk.img")
                                .fill()
                                .script_id("path")
                                .bind(&mut app.path);
                            b.button("Browse…").on_click(Msg::Browse(false));
                            b.button("Inspect GPT")
                                .on_click(Msg::Inspect)
                                .bind(&mut app.inspect);
                        });
                        b.row().spacing(12).children(|b| {
                            b.column().spacing(4).children(|b| {
                                b.label("Filesystem");
                                b.dropdown(&TYPES, 0).on_select(Msg::Kind);
                            });
                            b.column().spacing(4).children(|b| {
                                b.label("Size (MiB)");
                                b.text_field("16")
                                    .width(85)
                                    .script_id("size")
                                    .bind(&mut app.capacity);
                            });
                            b.column().spacing(4).children(|b| {
                                b.label("Partition name (optional)");
                                b.text_field("")
                                    .width(170)
                                    .script_id("name")
                                    .bind(&mut app.name);
                            });
                        });
                        b.label("Raw filesystem image (optional)");
                        b.row().spacing(6).children(|b| {
                            b.text_field("")
                                .fill()
                                .script_id("source")
                                .bind(&mut app.source);
                            b.button("Browse…").on_click(Msg::Browse(true));
                        });
                        b.label("Creates an empty yarix-fs volume.")
                            .wrap()
                            .bind(&mut app.details);
                        b.button("Add partition")
                            .on_click(Msg::Add)
                            .bind(&mut app.add);
                        b.button("Create GPT image")
                            .primary()
                            .on_click(Msg::Create)
                            .bind(&mut app.create);
                        b.text_area("Choose a filesystem and size to start a layout.")
                            .read_only(true)
                            .fill()
                            .script_id("result")
                            .bind(&mut app.status);
                    });
                });
            });
        });
        ui.set_visible(app.backup_page, false);
        ui.set_visible(app.planner, false);
        app.update(ui, Msg::Refresh);
        app.controls(ui);
        app
    }
    fn controls(&self, ui: &mut Ui<Msg>) {
        ui.set_enabled(self.create, !self.busy && !self.specs.is_empty());
        ui.set_enabled(self.inspect, !self.busy);
        ui.set_enabled(self.add, !self.busy && self.specs.len() < 128);
        ui.set_enabled(self.remove, !self.busy && self.selected.is_some());
    }
    fn layout(&mut self, ui: &mut Ui<Msg>) {
        let items = self
            .specs
            .iter()
            .enumerate()
            .map(|(i, s)| {
                ListItem::new(&format!(
                    "{}. {}  ·  {} MiB",
                    i + 1,
                    if s.name.is_empty() {
                        TYPES[s.kind]
                    } else {
                        &s.name
                    },
                    s.mib
                ))
                .icon(Icon::Drive, Tone::Accent)
            })
            .collect();
        ui.set_list_model(self.list, VecModel { items });
        ui.set_selected(self.list, self.selected);
        ui.set_text(
            self.summary,
            &format!(
                "GPT · {} partitions\n{} MiB allocated",
                self.specs.len(),
                self.specs.iter().map(|s| s.mib).sum::<u64>()
            ),
        );
        self.controls(ui);
    }
}
impl App for AppState {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::BackupKind(k) => self.backup_mode = k,
            Msg::BackupSelect(i) => {
                if let Some(Some(id)) = self.disk_ids.get(i) {
                    ui.set_text(self.backup_source, &format!("disk:{id}"));
                }
            }
            Msg::BackupBrowse(save) => {
                if save {
                    self.dialogs
                        .file(ui, FileDialog::save("backup.img").dir("/data/home"), |p| {
                            Msg::BackupPath(true, p)
                        });
                } else {
                    self.dialogs
                        .file(ui, FileDialog::open().dir("/data/home"), |p| {
                            Msg::BackupPath(false, p)
                        });
                }
            }
            Msg::BackupPath(save, Some(p)) => ui.set_text(
                if save {
                    self.backup_dest
                } else {
                    self.backup_source
                },
                &p,
            ),
            Msg::Backup if !self.backup_busy => {
                let source = String::from(ui.text(self.backup_source).trim());
                let dest = String::from(ui.text(self.backup_dest).trim());
                if source.is_empty() || dest.is_empty() {
                    ui.set_text(
                        self.backup_status,
                        "Choose a source and a destination file.",
                    );
                    return;
                }
                let mode = self.backup_mode;
                let cap = self.authority.clone();
                self.backup_busy = true;
                ui.set_enabled(self.backup_start, false);
                ui.set_text(self.backup_status, "Copying…");
                if let Err(e) = self.cx.background(
                    move || backup::copy(&source, &dest, mode, cap.as_deref()),
                    |r| Msg::BackupDone(r.map_err(image::err).and_then(|r| r)),
                ) {
                    self.update(ui, Msg::BackupDone(Err(image::err(e))));
                }
            }
            Msg::BackupDone(r) => {
                self.backup_busy = false;
                ui.set_enabled(self.backup_start, true);
                ui.set_text(
                    self.backup_status,
                    &r.unwrap_or_else(|e| format!("Backup failed: {e}")),
                );
            }
            Msg::Page(i) => {
                ui.set_visible(self.backup_page, i == 2);
                ui.set_visible(self.current, i == 0);
                ui.set_visible(self.planner, i == 1);
            }
            Msg::Refresh => {
                ui.set_enabled(self.refresh, false);
                if let Err(e) = self.cx.background(current_storage, |r| {
                    Msg::Inventory(
                        r.unwrap_or_else(|e| Storage::error(format!("Cannot read storage: {e:?}"))),
                    )
                }) {
                    ui.set_enabled(self.refresh, true);
                    self.update(
                        ui,
                        Msg::Inventory(Storage::error(format!("Cannot start refresh: {e:?}"))),
                    );
                }
            }
            Msg::Inventory(rows) => {
                self.disk_ids = rows.ids;
                ui.set_list_model(self.inventory, VecModel { items: rows.disks });
                ui.set_list_model(self.mounts, VecModel { items: rows.mounts });
                ui.set_enabled(self.refresh, true);
            }
            Msg::Dialog(m) => self.dialogs.update(ui, m),
            Msg::Browse(source) if !self.busy => {
                let dialog = FileDialog::open().dir("/data/home");
                if source {
                    self.dialogs
                        .file(ui, dialog.title("Select raw filesystem image"), Msg::Source)
                } else {
                    self.dialogs
                        .file(ui, dialog.title("Select a GPT image to inspect"), Msg::Path)
                }
            }
            Msg::Path(Some(path)) => {
                ui.set_text(self.path, &path);
                self.update(ui, Msg::Inspect);
            }
            Msg::Source(Some(path)) => {
                ui.set_text(self.source, &path);
                if let Ok(m) = yarixos_rt::fs::metadata(&path)
                    && m.len().is_multiple_of(1 << 20)
                {
                    ui.set_text(self.capacity, &format!("{}", m.len() >> 20));
                }
            }

            Msg::Kind(k) if k < TYPES.len() => {
                self.kind = k;
                if k == 1 && ui.text(self.capacity) == "16" {
                    ui.set_text(self.capacity, "64");
                }
                ui.set_text(self.details,match k{
            5=>"Btrfs: supply an existing raw Btrfs volume to copy, or leave blank to reserve unformatted Linux filesystem space.",
            0=>"Creates an empty yarix-fs volume.",1=>"Creates an empty FAT32 volume (34 MiB minimum).",
            3=>"Creates an empty ext2 volume (2–128 MiB).",4=>"Creates an empty journaled ext3 volume (8–128 MiB).",
            _=>"Creates an empty exFAT volume."});
            }
            Msg::Select(i) => {
                self.selected = (i < self.specs.len()).then_some(i);
                self.controls(ui);
            }
            Msg::Add if !self.busy => {
                let s = Spec {
                    kind: self.kind,
                    name: ui.text(self.name).trim().into(),
                    mib: ui.text(self.capacity).trim().parse().unwrap_or(0),
                    source: ui.text(self.source).trim().into(),
                };
                if let Err(e) = image::check(&s) {
                    ui.set_text(self.status, &e);
                    return;
                }
                self.specs.push(s);
                self.selected = Some(self.specs.len() - 1);
                self.layout(ui);
                ui.set_text(self.source, "");
                ui.set_text(self.name, "");
                ui.set_text(
                    self.status,
                    "Layout updated. Create GPT image writes to a new file.",
                );
            }
            Msg::Remove if !self.busy => {
                if let Some(i) = self.selected.take() {
                    self.specs.remove(i);
                    self.layout(ui);
                }
            }
            Msg::Create | Msg::Inspect if !self.busy => {
                let path = String::from(ui.text(self.path).trim());
                let create = matches!(msg, Msg::Create);
                if path.is_empty() {
                    ui.set_text(self.status, "Enter an image path.");
                    return;
                }
                let specs = self.specs.clone();
                self.busy = true;
                self.controls(ui);
                ui.set_text(
                    self.status,
                    if create {
                        "Creating and verifying disk image…"
                    } else {
                        "Reading partition table…"
                    },
                );
                let result = self.cx.background(
                    move || {
                        if create {
                            image::create(&path, &specs)?
                        }
                        image::inspect(&path)
                    },
                    |r| Msg::Done(r.map_err(image::err).and_then(|r| r)),
                );
                if let Err(e) = result {
                    self.update(ui, Msg::Done(Err(image::err(e))));
                }
            }
            Msg::Done(r) => {
                self.busy = false;
                self.controls(ui);
                match r {
                    Ok(rows) => ui.set_text(
                        self.status,
                        &format!(
                            "Verified GPT · {} partitions\n{}",
                            rows.len(),
                            rows.join("\n")
                        ),
                    ),
                    Err(e) => ui.set_text(self.status, &format!("Disk image: {e}")),
                }
            }
            _ => {}
        }
    }
}
#[derive(Clone, Default)]
struct Storage {
    ids: Vec<Option<u32>>,
    disks: Vec<ListItem>,
    mounts: Vec<ListItem>,
}
impl Storage {
    fn error(message: String) -> Self {
        Self {
            disks: alloc::vec![ListItem::new(&message)],
            ..Self::default()
        }
    }
}
fn current_storage() -> Storage {
    use yarixos_app::format::size;
    use yarixos_rt::abi::hardware::{DISK, PARTITION};
    fn label(raw: &[u8]) -> &str {
        core::str::from_utf8(raw.split(|b| *b == 0).next().unwrap_or_default()).unwrap_or("?")
    }
    let mut rows = Storage::default();
    match yarixos_rt::sysinfo::hardware_nodes() {
        Ok(nodes) => {
            for disk in nodes.iter().filter(|n| n.device.category == DISK) {
                let d = &disk.device;
                rows.ids.push(Some(disk.id as u32));
                rows.disks.push(
                    ListItem::new(label(&d.name))
                        .icon(Icon::Drive, Tone::Accent)
                        .cell("Disk")
                        .cell(&size(d.blocks.saturating_mul(d.first.into()))),
                );
                let mut parts = nodes
                    .iter()
                    .filter(|p| p.device.category == PARTITION && p.parent == disk.id)
                    .peekable();
                if parts.peek().is_none() {
                    rows.ids.push(None);
                    rows.disks
                        .push(ListItem::new("    No partition entries reported"));
                }
                for p in parts {
                    rows.ids.push(Some(disk.id as u32));
                    rows.disks.push(
                        ListItem::new(&format!("    {}", label(&p.device.name)))
                            .cell(label(&p.driver))
                            .cell(&size(p.device.blocks.saturating_mul(p.device.first.into()))),
                    );
                }
            }
            if rows.disks.is_empty() {
                rows.disks.push(ListItem::new("No block disks reported"));
            }
        }
        Err(e) => rows
            .disks
            .push(ListItem::new(&format!("Disk inventory unavailable: {e:?}"))),
    }
    match yarixos_app::storage::volumes() {
        Ok(volumes) => {
            for v in volumes {
                let s = &v.stats;
                let capacity = |bytes| {
                    if s.total_blocks == 0 {
                        String::from("—")
                    } else {
                        size(bytes)
                    }
                };
                rows.mounts.push(
                    ListItem::new(&v.path)
                        .cell(&s.name)
                        .cell(&capacity(s.avail_bytes()))
                        .cell(&capacity(s.total_bytes()))
                        .cell(if s.read_only() {
                            "Read-only"
                        } else {
                            "Read-write"
                        }),
                );
            }
        }
        Err(e) => rows.mounts.push(ListItem::new(&format!(
            "Mount information unavailable: {e:?}"
        ))),
    }
    rows
}
fn main() -> i32 {
    let args: Vec<_> = yarixos_rt::process::args().skip(1).collect();
    if args.is_empty() {
        return run(
            WindowOptions::new("Disk Partitioner", 780, 520)
                .min_size(680, 500)
                .app("Disk Partitioner", Icon::Drive)
                .open_functions(),
            AppState::build,
        );
    }
    let mut io = yarixos_rt::cli::Io::take();
    use core::fmt::Write;
    let result = (|| -> image::Result<Vec<String>> {
        match args.as_slice() {
            ["--backup", mode, source, dest] => {
                let kind = ["full","mbr","efi"].iter().position(|k|k==mode).ok_or("Use full, mbr or efi")?;
                let cap=yarixos_rt::process::take_startup_handle_of_type(yarixos_rt::abi::obj::RESOURCE);
                Ok(alloc::vec![backup::copy(source,dest,kind,cap.as_ref())?])
            }
            ["--storage"] => {
                let storage = current_storage();
                Ok(storage.disks.iter().chain(&storage.mounts).map(|row| row.cells.join("  ")).collect())
            }
            ["--inspect", path] => image::inspect(path),
            ["--create", path, entries @ ..] => {
                let mut specs = Vec::new();
                for entry in entries {
                    let mut fields = entry.splitn(3, ':');
                    let k = fields.next().unwrap_or("");
                    let kind = TYPES
                        .iter()
                        .position(|t| t.eq_ignore_ascii_case(k) || (*t == "yarix-fs" && k.eq_ignore_ascii_case("yarixfs")))
                        .ok_or("Unknown filesystem")?;
                    specs.push(Spec {
                        kind,
                        name: String::new(),
                        mib: fields
                            .next()
                            .and_then(|s| s.parse().ok())
                            .ok_or("Expected TYPE:MiB")?,
                        source: fields.next().unwrap_or("").into(),
                    });
                }
                image::create(path, &specs)?;
                image::inspect(path)
            }
            _ => Err(
                "usage: partitioner [--backup full|mbr|efi SOURCE NEW_FILE | --storage | --inspect FILE | --create NEW_FILE TYPE:MiB[:SOURCE] ...]"
                    .into(),
            ),
        }
    })();
    match result {
        Ok(rows) => {
            for row in rows {
                let _ = writeln!(io.out, "{row}");
            }
            0
        }
        Err(e) => {
            let _ = writeln!(io.err(), "partitioner: {e}");
            1
        }
    }
}
