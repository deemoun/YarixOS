#![no_std]
#![no_main]

extern crate alloc;
use alloc::{format, string::String, vec::Vec};
use vibe_app::format::size;
use vibe_rt::{
    Error,
    fs::{self, FsStats},
};
use yarix_sdk::{
    prelude::*,
    ui::{Align, ListItem, PanelStyle, Tone, VecModel},
};
yarix_sdk::entry!(main);

#[derive(Clone)]
struct Volume {
    path: String,
    stats: FsStats,
}

impl Volume {
    fn title(&self) -> &str {
        match self.path.as_str() {
            "/" => "System image",
            "/data" => "Data volume",
            "/shared" => "Host share",
            path => path,
        }
    }
}

/// The VFS exposes immediate child mounts as directory entries, including synthetic
/// mount points. Ordinary directories on the root image share its filesystem ID.
fn volumes() -> vibe_rt::Result<Vec<Volume>> {
    let root = fs::statfs("/")?;
    let mut volumes = alloc::vec![Volume {
        path: "/".into(),
        stats: root
    }];
    for item in fs::read_dir("/")? {
        let item = item?;
        if !item.is_dir() {
            continue;
        }
        let path = fs::path::join("/", &item.name);
        let stats = fs::statfs(&path)?;
        if !volumes.iter().any(|v| v.stats.fs_id == stats.fs_id) {
            volumes.push(Volume { path, stats });
        }
    }
    for base in ["/media","/data"] {
        if base=="/data"{if let Ok(stats)=fs::statfs(base) && !volumes.iter().any(|v|v.stats.fs_id==stats.fs_id){volumes.push(Volume{path:base.into(),stats})}continue}
        if let Ok(items)=fs::read_dir(base){for item in items.flatten(){let path=fs::path::join(base,&item.name);if let Ok(stats)=fs::statfs(&path)&&!volumes.iter().any(|v|v.stats.fs_id==stats.fs_id){volumes.push(Volume{path,stats})}}}
    }
    volumes.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(volumes)
}

#[derive(Clone)]
enum Msg {
    Changed,
    Refresh,
    Loaded(Result<Vec<Volume>, Error>),
    Select(usize),
}

struct DiskUtility {
    cx: Context<Msg>,
    volumes: Vec<Volume>,
    selected: usize,
    loading: bool,
    pending: bool,
    watch: Option<vibe_rt::sysinfo::HardwareWatch>,
    list: WidgetId,
    title: WidgetId,
    summary: WidgetId,
    progress: WidgetId,
    fields: [WidgetId; 7],
    refresh: WidgetId,
    status: WidgetId,
}

impl DiskUtility {
    fn build(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> Self {
        let mut app = Self {
            cx: cx.clone(),
            volumes: Vec::new(),
            selected: 0,
            loading: false,
            pending:false, watch:None,
            list: WidgetId::NONE,
            title: WidgetId::NONE,
            summary: WidgetId::NONE,
            progress: WidgetId::NONE,
            fields: [WidgetId::NONE; 7],
            refresh: WidgetId::NONE,
            status: WidgetId::NONE,
        };
        ui.build(|b| {
            b.row().fill().align_items(Align::Stretch).children(|b| {
                b.column()
                    .width(172)
                    .style(PanelStyle::Sidebar)
                    .padding(12)
                    .spacing(10)
                    .children(|b| {
                        b.heading("Volumes");
                        b.list(VecModel { items: Vec::new() })
                            .transparent()
                            .row_height(38)
                            .fill()
                            .on_select(Msg::Select)
                            .script_id("volumes")
                            .bind(&mut app.list);
                        b.button("Refresh")
                            .on_click(Msg::Refresh)
                            .script_id("refresh")
                            .bind(&mut app.refresh);
                    });
                b.column().fill().padding(18).spacing(10).children(|b| {
                    b.row().spacing(10).children(|b| {
                        b.icon(Icon::Drive, 32).tone(Tone::Accent);
                        b.heading("Disk Utility").bind(&mut app.title);
                    });
                    b.label("").script_id("capacity").bind(&mut app.summary);
                    b.progress(0.0).bind(&mut app.progress);
                    b.card().padding(12).spacing(6).children(|b| {
                        for (label, id) in [
                            "Format",
                            "Mount point",
                            "Access",
                            "Used",
                            "Free",
                            "Reserved",
                            "Block size",
                        ]
                        .into_iter()
                        .zip(&mut app.fields)
                        {
                            b.row().spacing(8).children(|b| {
                                b.caption(label).width(94);
                                b.label("—").bind(id);
                            });
                        }
                    });
                    b.caption("").wrap().bind(&mut app.status);
                });
            });
        });
        if let Ok(w)=vibe_rt::sysinfo::HardwareWatch::new() && cx.watch(&w,vibe_rt::abi::signals::SIGNALED,|_|Msg::Changed).is_ok() {
            app.watch=Some(w);
        }
        app.update(ui, Msg::Refresh);
        app
    }

    fn show(&self, ui: &mut Ui<Msg>) {
        let Some(v) = self.volumes.get(self.selected) else {
            return;
        };
        let s = &v.stats;
        ui.set_text(self.title, v.title());
        let total = s.total_bytes();
        let used = total.saturating_sub(s.free_bytes());
        let known = s.total_blocks != 0;
        let amount = |n| {
            if known {
                size(n)
            } else {
                String::from("Unavailable")
            }
        };
        ui.set_visible(self.progress, known);
        if known {
            ui.set_value(self.progress, used as f32 / total as f32);
            ui.set_text(
                self.summary,
                &format!("{} available of {}", size(s.avail_bytes()), size(total)),
            );
        } else {
            ui.set_text(self.summary, "Capacity unavailable");
        }
        let access = if s.read_only() {
            "Read-only"
        } else {
            "Read-write"
        };
        let format = match s.name.strip_prefix("vibefs ") {
            Some(device) => format!("VibeFS ({device})"),
            None if s.name == "virtio-9p" => "9P host share".into(),
            None => s.name.clone(),
        };
        let values = [
            format,
            v.path.clone(),
            access.into(),
            amount(used),
            amount(s.free_bytes()),
            amount(s.free_bytes().saturating_sub(s.avail_bytes())),
            size(u64::from(s.block_size)),
        ];
        for (id, val) in self.fields.iter().zip(values) {
            ui.set_text(*id, &val);
        }
        ui.set_text(
            self.status,
            if s.has_errors() {
                "Filesystem errors detected. The volume is read-only."
            } else if !known {
                "This filesystem does not report capacity."
            } else {
                ""
            },
        );
    }
}

impl App for DiskUtility {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Changed=>{
                if let Some(w)=&self.watch {let _=w.acknowledge();}
                if self.loading {self.pending=true;} else {self.update(ui,Msg::Refresh);}
            }
            Msg::Refresh if !self.loading => {
                match self
                    .cx
                    .background(volumes, |r| Msg::Loaded(r.and_then(|r| r)))
                {
                    Ok(_) => {
                        self.loading = true;
                        ui.set_enabled(self.refresh, false);
                        ui.set_text(self.status, "Reading volumes…");
                    }
                    Err(e) => ui.set_text(self.status, &format!("Cannot start refresh ({e:?})")),
                }
            }
            Msg::Loaded(result) => {
                self.loading = false;
                if core::mem::take(&mut self.pending) {self.update(ui,Msg::Refresh); return;}
                ui.set_enabled(self.refresh, true);
                match result {
                    Ok(volumes) => {
                        let old = self
                            .volumes
                            .get(self.selected)
                            .map(|v| v.path.as_str())
                            .unwrap_or("/data");
                        self.selected = volumes.iter().position(|v| v.path == old).unwrap_or(0);
                        let items = volumes
                            .iter()
                            .map(|v| ListItem::new(v.title()).icon(Icon::Drive, Tone::Accent))
                            .collect();
                        self.volumes = volumes;
                        ui.set_list_model(self.list, VecModel { items });
                        ui.set_selected(self.list, Some(self.selected));
                        self.show(ui);
                    }
                    Err(e) => ui.set_text(self.status, &format!("Cannot refresh volumes ({e:?})")),
                }
            }
            Msg::Select(index) if index < self.volumes.len() => {
                self.selected = index;
                self.show(ui);
            }
            _ => {}
        }
    }
}

fn main() -> i32 {
    run(
        WindowOptions::new("Disk Utility", 600, 410)
            .min_size(510, 390)
            .app("Disk Utility", Icon::Drive)
            .open_functions(),
        DiskUtility::build,
    )
}
