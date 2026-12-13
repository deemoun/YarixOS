//! Visible-only, asynchronous view. Never wait for init on the UI thread.
use super::*;
use yarixos_rt::services::{crash_report, names, request};

pub(super) struct Panel {
    pub root: WidgetId,
    title: WidgetId,
    detail: WidgetId,
    notice: WidgetId,
    events: WidgetId,
    crash: WidgetId,
    current: usize,
    busy: bool,
    again: bool,
    last: u64,
    rights: [WidgetId; 4],
    grants: String,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            root: WidgetId::NONE,
            title: WidgetId::NONE,
            detail: WidgetId::NONE,
            notice: WidgetId::NONE,
            events: WidgetId::NONE,
            crash: WidgetId::NONE,
            current: 0,
            busy: false,
            again: false,
            last: 0,
            rights: [WidgetId::NONE; 4],
            grants: String::new(),
        }
    }
}
impl Panel {
    pub fn build(&mut self, b: &mut Builder<'_, Msg>, visible: bool) {
        self.root = b
            .scroll()
            .fill()
            .visible(visible)
            .padding(16)
            .spacing(8)
            .children(|b| {
                b.row().spacing(8).children(|b| {
                    b.heading("Managed services").fill();
                    b.button("Refresh").on_click(Msg::Control("refresh"));
                });
                b.row().spacing(6).children(|b| {
                    for (i, n) in names().enumerate() {
                        b.button(n).on_click(Msg::Job(i));
                    }
                });
                b.heading("").bind(&mut self.title);
                b.label("").wrap().bind(&mut self.detail);
                b.row().spacing(6).children(|b| {
                    for (name, cmd) in [
                        ("Start", "start"),
                        ("Stop", "stop"),
                        ("Restart", "restart"),
                        ("Enable at boot", "enable"),
                        ("Disable", "disable"),
                    ] {
                        b.button(name).on_click(Msg::Control(cmd));
                    }
                });
                b.separator();
                b.heading("Sandbox permissions");
                b.caption(
                    "Toggle a grant within the allowed set. Running services restart on change.",
                )
                .wrap();
                b.row().spacing(6).children(|b| {
                    for (i, (name, cmd)) in [
                        ("Read", "read"),
                        ("Write", "write"),
                        ("Network", "net"),
                        ("Threads", "threads"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        b.button(name)
                            .on_click(Msg::Control(cmd))
                            .bind(&mut self.rights[i]);
                    }
                });
                b.label("").wrap().bind(&mut self.notice);
                b.separator();
                b.heading("Recent events");
                b.label("").small().wrap().bind(&mut self.events);
                b.heading("Last application fault");
                b.label("").small().wrap().bind(&mut self.crash);
            });
    }
    pub fn refresh(&mut self, cx: &Context<Msg>, ui: &mut Ui<Msg>, op: &'static str) {
        if self.busy {
            if !op.is_empty() {
                ui.set_text(self.notice, "Refresh in progress. Try again shortly.");
            }
            return;
        }
        let index = self.current;
        let Some(name) = names().nth(index) else {
            return;
        };
        let cmd = match op {
            "" | "refresh" => String::new(),
            "read" | "write" | "threads" | "net" => {
                let granted = self
                    .grants
                    .split(',')
                    .any(|v| v == op || op == "read" && v == "write");
                format!("permit {name} {op} {}", if granted { "off" } else { "on" })
            }
            _ => format!("{op} {name}"),
        };
        self.busy = true;
        self.last = Instant::now().as_nanos();
        if cx
            .background(
                move || {
                    let msg = if cmd.is_empty() {
                        String::new()
                    } else {
                        request(&cmd).unwrap_or_else(|e| e)
                    };
                    let status = request(&format!("status {name}")).unwrap_or_else(|e| e);
                    let log = request("log").unwrap_or_else(|e| e);
                    let lines = log.lines().rev().take(6).collect::<Vec<_>>().join("\n");
                    (msg, status, lines, crash_report())
                },
                move |r| Msg::JobResult(index, r.ok()),
            )
            .is_err()
        {
            self.busy = false;
            ui.set_text(self.notice, "Cannot start service query");
        }
    }
    pub fn select(&mut self, cx: &Context<Msg>, ui: &mut Ui<Msg>, index: usize) {
        self.current = index;
        self.grants.clear();
        ui.set_text(self.notice, "");
        ui.set_text(self.detail, "Loading…");
        ui.set_text(self.title, names().nth(index).unwrap_or(""));
        if self.busy {
            self.again = true
        } else {
            self.refresh(cx, ui, "")
        }
    }
    pub fn apply(
        &mut self,
        cx: &Context<Msg>,
        ui: &mut Ui<Msg>,
        index: usize,
        result: Option<(String, String, String, String)>,
    ) {
        self.busy = false;
        if self.again || index != self.current {
            self.again = false;
            self.refresh(cx, ui, "");
            return;
        }
        let Some((msg, status, events, trace)) = result else {
            ui.set_text(self.notice, "Query failed");
            return;
        };
        self.grants = status
            .split_whitespace()
            .find_map(|v| v.strip_prefix("grants="))
            .unwrap_or("")
            .into();
        ui.set_text(self.title, names().nth(index).unwrap_or(""));
        let allowed = status
            .split_once("Allowed ")
            .and_then(|(_, s)| s.split_whitespace().next())
            .unwrap_or("");
        for (i, (name, key)) in [
            ("Read", "read"),
            ("Write", "write"),
            ("Network", "net"),
            ("Threads", "threads"),
        ]
        .into_iter()
        .enumerate()
        {
            let has = |list: &str| {
                list.split(',')
                    .any(|v| v == key || key == "read" && v == "write")
            };
            ui.set_enabled(self.rights[i], has(allowed));
            ui.set_text(
                self.rights[i],
                &format!("{name} {}", if has(&self.grants) { "on" } else { "off" }),
            );
        }
        ui.set_text(self.detail, &status);
        if !msg.is_empty() {
            ui.set_text(self.notice, &msg);
        }
        ui.set_text(
            self.events,
            if events.is_empty() {
                "No events since boot"
            } else {
                &events
            },
        );
        ui.set_text(self.crash, &trace);
    }
    pub fn sample(&mut self, cx: &Context<Msg>, ui: &mut Ui<Msg>) {
        if Instant::now().as_nanos().saturating_sub(self.last) >= 3_000_000_000 || self.last == 0 {
            self.refresh(cx, ui, "")
        }
    }
}
