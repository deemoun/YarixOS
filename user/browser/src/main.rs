#![no_std]
#![no_main]
extern crate alloc;
use alloc::{format, string::String, vec::Vec};
use yarix_sdk::{
    prelude::*,
    ui::{Align, CanvasEvent, Key, MouseButton},
};
yarix_sdk::entry!(main);

mod manual;
mod netsurf;
mod page;

use page::Page;
const HOME: &str = "https://yarygintech.com/";
#[derive(Clone, Copy)]
enum Nav {
    New,
    At(usize),
}
#[derive(Clone)]
enum Msg {
    Go,
    Home,
    Back,
    Forward,
    Reload,
    Event(CanvasEvent),
    Text,
    Done(Nav, Result<Page, String>),
}
struct Browser {
    cx: Context<Msg>,
    address: WidgetId,
    body: WidgetId,
    plain: WidgetId,
    status: WidgetId,
    message: String,
    back: WidgetId,
    forward: WidgetId,
    reload: WidgetId,
    go: WidgetId,
    home: WidgetId,
    history: Vec<String>,
    index: usize,
    page: Page,
    pressed: Option<usize>,
    busy: bool,
    help: bool,
}
impl Browser {
    fn build(ui: &mut Ui<Msg>, cx: &Context<Msg>) -> Self {
        let none = WidgetId::NONE;
        let help = yarixos_rt::process::args().nth(1) == Some("--manual");
        let mut a = Self {
            help,
            cx: cx.clone(),
            address: none,
            body: none,
            plain: none,
            status: none,
            message: String::new(),
            back: none,
            forward: none,
            reload: none,
            go: none,
            home: none,
            history: Vec::new(),
            index: 0,
            page: Page::default(),
            pressed: None,
            busy: false,
        };
        let initial = yarixos_rt::process::args()
            .nth(1)
            .map(String::from)
            .unwrap_or_else(|| HOME.into());
        let ui_color = ui.theme().colors.surface;
        ui.build(|b| {
            b.column()
                .fill()
                .align_items(Align::Stretch)
                .padding(10)
                .spacing(8)
                .children(|b| {
                    b.row().spacing(6).children(|b| {
                        b.button("Back").on_click(Msg::Back).bind(&mut a.back);
                        b.button("Forward")
                            .on_click(Msg::Forward)
                            .bind(&mut a.forward);
                        b.button("Home").on_click(Msg::Home).bind(&mut a.home);
                        b.button("Reload").on_click(Msg::Reload).bind(&mut a.reload);
                        b.text_field(if help { "" } else { &initial })
                            .placeholder(if help { "Search manuals" } else { "Address" })
                            .fill()
                            .script_id("address")
                            .on_submit(Msg::Go)
                            .bind(&mut a.address);
                        b.button("Text").on_click(Msg::Text);
                        b.button(if help { "Search" } else { "Go" })
                            .on_click(Msg::Go)
                            .bind(&mut a.go);
                    });
                    b.canvas(ui_color)
                        .fill()
                        .focusable()
                        .on_event(Msg::Event)
                        .script_id("page")
                        .bind(&mut a.body);
                    b.text_area("")
                        .wrap(true)
                        .read_only(true)
                        .fill()
                        .bind(&mut a.plain);
                    b.label("").script_id("status").bind(&mut a.status);
                });
        });
        ui.set_visible(a.plain, false);
        a.update(ui, if help { Msg::Home } else { Msg::Go });
        a
    }
    fn controls(&self, ui: &mut Ui<Msg>) {
        for id in [self.address, self.go, self.home] {
            ui.set_enabled(id, !self.busy);
        }
        ui.set_enabled(self.back, !self.busy && self.index > 0);
        ui.set_enabled(
            self.forward,
            !self.busy && self.index + 1 < self.history.len(),
        );
        ui.set_enabled(self.reload, !self.busy && !self.history.is_empty());
    }
}
impl App for Browser {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        let (nav, target) = match msg {
            Msg::Done(nav, result) => {
                self.busy = false;
                match result {
                    Ok(page) => {
                        match nav {
                            Nav::New => {
                                self.history.truncate(self.index + 1);
                                if self.history.len() == 64 {
                                    self.history.remove(0);
                                }
                                self.index = self.history.len();
                                self.history.push(page.url.clone());
                            }
                            Nav::At(i) => {
                                self.index = i;
                                self.history[i] = page.url.clone();
                            }
                        }
                        ui.set_text(
                            self.address,
                            if self.help {
                                page.url.strip_prefix(manual::SEARCH).unwrap_or("")
                            } else {
                                &page.url
                            },
                        );
                        self.page = page;
                        self.pressed = None;
                        ui.set_visible(self.plain, false);
                        ui.set_visible(self.body, true);
                        ui.set_text(self.plain, "");
                        ui.draw_canvas(self.body, |d| self.page.draw(d));
                        self.message = if self.help {
                            String::new()
                        } else {
                            format!("Links: {}", self.page.count())
                        };
                        ui.set_text(self.status, &self.message);
                    }
                    Err(e) => {
                        self.message = format!("Load failed: {e}");
                        ui.set_text(self.status, &self.message);
                        if !self.help
                            && let Some(url) = self.history.get(self.index)
                        {
                            ui.set_text(self.address, url);
                        }
                    }
                }
                self.controls(ui);
                return;
            }
            Msg::Event(CanvasEvent::Resized(_)) => {
                ui.draw_canvas(self.body, |d| self.page.draw(d));
                return;
            }
            _ if self.busy => return,
            Msg::Go if self.help => {
                let query = ui.text(self.address).trim();
                (
                    Nav::New,
                    if query.is_empty() {
                        manual::HOME.into()
                    } else {
                        format!("{}{query}", manual::SEARCH)
                    },
                )
            }
            Msg::Go => (Nav::New, String::from(ui.text(self.address).trim())),
            Msg::Home => (Nav::New, if self.help { manual::HOME } else { HOME }.into()),
            Msg::Text => {
                let show = ui.is_visible(self.body);
                if show {
                    ui.set_text(self.plain, &self.page.text);
                }
                ui.set_visible(self.body, !show);
                ui.set_visible(self.plain, show);
                if !show {
                    ui.draw_canvas(self.body, |d| self.page.draw(d));
                }
                return;
            }
            Msg::Event(e) => {
                let mut target = None;
                match e {
                    CanvasEvent::Scroll { dy, .. } => {
                        self.page.scroll = self.page.scroll.saturating_add(dy)
                    }
                    CanvasEvent::KeyDown { key, .. } => {
                        let h = ui.rect(self.body).h;
                        let step = ui.scale().px(42);
                        self.page.scroll = match key {
                            Key::Up => self.page.scroll - step,
                            Key::Down => self.page.scroll + step,
                            Key::Home => 0,
                            Key::End => i32::MAX,
                            Key::PageUp => self.page.scroll - h,
                            Key::PageDown | Key::Char(' ') => self.page.scroll + h,
                            _ => return,
                        }
                    }
                    CanvasEvent::PointerDown {
                        pos,
                        button: MouseButton::Left,
                        ..
                    } => {
                        self.pressed = self.page.hit(pos);
                        return;
                    }
                    CanvasEvent::PointerUp {
                        pos,
                        button: MouseButton::Left,
                    } => {
                        if let Some(i) = self.pressed.take()
                            && self.page.hit(pos) == Some(i)
                        {
                            target = self.page.target(i).map(String::from)
                        }
                    }
                    CanvasEvent::PointerLeave => {
                        ui.set_text(self.status, &self.message);
                        return;
                    }
                    CanvasEvent::PointerMove { pos, .. } => {
                        if let Some(url) = self.page.hit(pos).and_then(|i| self.page.target(i)) {
                            ui.set_text(self.status, url);
                        } else {
                            ui.set_text(self.status, &self.message);
                        }
                        return;
                    }
                    _ => return,
                }
                if let Some(url) = target {
                    (Nav::New, url)
                } else {
                    ui.draw_canvas(self.body, |d| self.page.draw(d));
                    return;
                }
            }
            other => {
                let i = match other {
                    Msg::Back => self.index.saturating_sub(1),
                    Msg::Forward => self.index + 1,
                    _ => self.index,
                };
                let Some(url) = self.history.get(i) else {
                    return;
                };
                (Nav::At(i), url.clone())
            }
        };
        if target.is_empty() {
            return;
        }
        let theme = *ui.theme();
        let width = ui
            .rect(if ui.is_visible(self.body) {
                self.body
            } else {
                self.plain
            })
            .w
            .max(320);
        let help = self.help;
        match self.cx.background(
            move || {
                if help && let Some(query) = target.strip_prefix(manual::SEARCH) {
                    let mut result = page::render(manual::results(query)?, theme, width)?;
                    result.url = target;
                    Ok(result)
                } else {
                    page::read(&target, theme, width)
                }
            },
            move |r| Msg::Done(nav, r.map_err(|e| format!("{e:?}")).and_then(|v| v)),
        ) {
            Ok(_) => {
                self.busy = true;
                ui.set_text(self.status, "Loading…");
            }
            Err(e) => ui.set_text(self.status, &format!("Cannot start browser worker: {e:?}")),
        }
        self.controls(ui);
    }
}
fn main() -> i32 {
    let help = yarixos_rt::process::args().nth(1) == Some("--manual");
    let name = if help { "Help" } else { "Browser" };
    run(
        WindowOptions::new(
            name,
            if help { 800 } else { 1140 },
            if help { 570 } else { 710 },
        )
        .min_size(600, 340)
        .app(name, if help { Icon::Info } else { Icon::Browser })
        .open_functions(),
        Browser::build,
    )
}
