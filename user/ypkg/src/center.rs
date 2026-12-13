//! Software Center shares the CLI transaction and policy code.
use super::*;
use yarix_sdk::prelude::*;
#[derive(Clone)]
enum Msg {
    Step(bool),
    Act(&'static str),
    Cap(&'static str, u8),
    Confirm,
    Done(String),
}
struct Center {
    cx: Context<Msg>,
    names: Vec<String>,
    index: usize,
    title: WidgetId,
    description: WidgetId,
    status: WidgetId,
    pending: String,
    busy: bool,
}
impl Center {
    fn new(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> Self {
        let mut c = Self {
            cx: cx.clone(),
            names: Vec::new(),
            index: 0,
            title: WidgetId::NONE,
            description: WidgetId::NONE,
            status: WidgetId::NONE,
            pending: String::new(),
            busy: false,
        };
        ui.build(|b| {
            b.column().fill().padding(18).spacing(12).children(|b| {
                b.heading("Software Center");
                b.row().spacing(8).children(|b| {
                    b.button("Previous").on_click(Msg::Step(false));
                    b.heading("").fill().bind(&mut c.title);
                    b.button("Next").on_click(Msg::Step(true));
                });
                b.label("").wrap().bind(&mut c.description);
                b.row().spacing(6).children(|b| {
                    for (label, cmd) in [
                        ("Install", "install"),
                        ("Launch", "run"),
                        ("Verify", "verify"),
                        ("Upgrade", "upgrade"),
                        ("Remove", "remove"),
                    ] {
                        b.button(label).on_click(Msg::Act(cmd));
                    }
                });
                b.separator();
                b.heading("Permissions");
                b.caption("Choose a permission to change it for future launches.");
                b.row().spacing(6).children(|b| {
                    for (cap, flag) in [
                        ("net", NET),
                        ("gui", GUI),
                        ("read", READ),
                        ("write", WRITE),
                        ("threads", WORKERS),
                    ] {
                        b.button(cap).on_click(Msg::Cap(cap, flag));
                    }
                });
                b.row().spacing(6).children(|b| {
                    b.button("Refresh repository").on_click(Msg::Act("update"));
                    b.button("Roll back transaction")
                        .on_click(Msg::Act("rollback"));
                });
                b.label("").wrap().fill().bind(&mut c.status);
                b.row().spacing(10).children(|b| {
                    b.button("Cancel").on_click(Msg::Act("cancel"));
                    b.button("Confirm").on_click(Msg::Confirm);
                });
            });
        });
        c.refresh(ui);
        c
    }
    fn refresh(&mut self, ui: &mut Ui<Msg>) {
        let db = match Db::load() {
            Ok(d) => d,
            Err(e) => {
                ui.set_text(self.status, e);
                return;
            }
        };
        self.names.clear();
        for p in db.available.iter().chain(db.active.iter().map(|i| &i.pkg)) {
            let n = p.manifest().name;
            if !self.names.iter().any(|x| x == n) {
                self.names.push(n.into());
            }
        }
        self.index = self.index.min(self.names.len().saturating_sub(1));
        if let Some(name) = self.names.get(self.index) {
            ui.set_text(self.title, name);
            ui.set_text(self.description, &describe(&db, name).unwrap_or_default());
        }
    }
    fn execute(&mut self, ui: &mut Ui<Msg>) {
        let cmd = core::mem::take(&mut self.pending);
        if cmd.is_empty() {
            return;
        }
        self.busy = true;
        ui.set_text(self.status, "Working…");
        if self
            .cx
            .background(
                move || {
                    let fields: Vec<_> = cmd.split_whitespace().collect();
                    let r = if let ["run", n] = fields.as_slice() {
                        Db::load()
                            .and_then(|db| db.launch(n, &[], true))
                            .map(|_| String::from("Launched"))
                    } else {
                        action(&fields)
                    };
                    r.unwrap_or_else(String::from)
                },
                |r| Msg::Done(r.unwrap_or_else(|_| "Worker failed".into())),
            )
            .is_err()
        {
            self.busy = false;
            ui.set_text(self.status, "Cannot start worker");
        }
    }
}
impl App for Center {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        if let Msg::Done(s) = msg {
            self.busy = false;
            self.refresh(ui);
            ui.set_text(self.status, &s);
            return;
        }
        if self.busy {
            return;
        }
        let Some(n) = self.names.get(self.index) else {
            return;
        };
        match msg {
            Msg::Step(next) => {
                let len = self.names.len();
                self.index = (self.index + if next { 1 } else { len - 1 }) % len;
                self.pending.clear();
                ui.set_text(self.status, "");
                self.refresh(ui);
                return;
            }
            Msg::Act("cancel") => {
                self.pending.clear();
                ui.set_text(self.status, "Cancelled");
                return;
            }
            Msg::Act(op) => {
                self.pending = if matches!(op, "rollback" | "update") {
                    op.into()
                } else {
                    format!("{op} {n}")
                };
                if matches!(op, "run" | "verify" | "update") {
                    self.execute(ui);
                    return;
                }
            }
            Msg::Cap(cap, bit) => {
                self.pending.clear();
                let Ok(db) = Db::load() else { return };
                let Some(i) = get(&db.active, n) else {
                    ui.set_text(self.status, "Install this package first.");
                    return;
                };
                if i.pkg.manifest().rights & bit == 0 {
                    ui.set_text(
                        self.status,
                        "The manifest does not request this permission.",
                    );
                    return;
                }
                self.pending = format!(
                    "permit {n} {cap} {}",
                    if i.grant & bit != 0 { "off" } else { "on" }
                );
            }
            Msg::Confirm => {
                self.execute(ui);
                return;
            }
            Msg::Done(_) => return,
        }
        ui.set_text(self.status, &format!("Confirm {}?", self.pending));
    }
}
pub fn open() -> i32 {
    run(
        WindowOptions::new("Software Center", 620, 540).app("Software Center", Icon::Grid),
        Center::new,
    )
}
