//! W16Run shell dialogs. No executable content from Help files is evaluated.
use super::*;
use alloc::format;
use yarixos_gfx::{Color, Filter, Point, Rect, TextStyle, View, draw_text, measure};
use yarixos_rt::fs;

#[derive(Clone)]
enum Message {
    Canvas(CanvasEvent),
    Close,
}
struct About {
    cx: Context<Message>,
    area: WidgetId,
    title: String,
    detail: String,
    icon: Option<alloc::boxed::Box<[u32; 1024]>>,
    memory: String,
}
impl App for About {
    type Msg = Message;
    fn update(&mut self, ui: &mut Ui<Message>, msg: Message) {
        let k = ui.scale();
        let px = |v| k.px(v);
        let ok = Rect::new(px(416), px(43), px(86), px(30));
        match msg {
            Message::Close => self.cx.quit(0),
            Message::Canvas(CanvasEvent::PointerDown {
                pos,
                button: MouseButton::Left,
                ..
            }) if ok.contains(pos) => self.cx.quit(0),
            Message::Canvas(CanvasEvent::Resized(_)) => ui.draw_canvas(self.area, |d| {
                let black = Color::hex(0);
                let blue = Color::hex(0x000080);
                let gray = Color::hex(0xc0c0c0);
                let c = &mut d.canvas;
                let bounds = c.bounds();
                c.clear(Color::WHITE);
                c.stroke_rect(bounds, px(4), blue);
                c.fill_rect(Rect::new(px(6), px(6), bounds.w - px(12), px(24)), blue);
                c.fill_rect(Rect::new(px(6), px(6), px(25), px(24)), gray);
                c.fill_rect(Rect::new(px(12), px(16), px(13), px(3)), black);
                let font = TextStyle::new(d.theme.fonts.ui, px(16) as f32, black);
                let white = TextStyle::new(d.theme.fonts.ui, px(16) as f32, Color::WHITE);
                let heading = format!("About {}", self.title);
                draw_text(
                    c,
                    d.glyphs,
                    &white,
                    Point::new((bounds.w - measure(&white, &heading) as i32) / 2, px(24)),
                    &heading,
                );
                c.fill_rect(ok, gray);
                c.stroke_rect(ok, px(2), black);
                c.fill_rect(
                    Rect::new(ok.x + px(3), ok.y + px(3), ok.w - px(6), px(2)),
                    Color::WHITE,
                );
                draw_text(c, d.glyphs, &font, Point::new(px(448), px(64)), "OK");
                if let Some(image) = self.icon.as_deref().and_then(|p| View::new(p, 32, 32, 32)) {
                    c.blit_scaled(
                        &image,
                        image.bounds(),
                        Rect::new(px(22), px(46), px(64), px(64)),
                        Filter::Nearest,
                    );
                } else {
                    c.fill_rect(Rect::new(px(22), px(46), px(64), px(64)), blue);
                    draw_text(c, d.glyphs, &white, Point::new(px(37), px(84)), "W16");
                }
                for y in [127, 206] {
                    c.fill_rect(Rect::new(px(108), px(y), px(394), px(2)), black);
                }
                for (y, s) in [
                    (60, self.title.as_str()),
                    (84, "Version 3.11 compatibility"),
                    (108, self.detail.as_str()),
                    (157, "W16Run on YarixOS"),
                    (184, "16-bit application environment"),
                    (236, "386 Enhanced Mode"),
                    (264, "Host memory"),
                    (290, "System resources"),
                ] {
                    draw_text(c, d.glyphs, &font, Point::new(px(108), px(y)), s);
                }
                draw_text(
                    c,
                    d.glyphs,
                    &font,
                    Point::new(px(284), px(264)),
                    &self.memory,
                );
                draw_text(
                    c,
                    d.glyphs,
                    &font,
                    Point::new(px(284), px(290)),
                    "Managed by YarixOS",
                );
            }),
            _ => {}
        }
    }
}
pub fn about(name: &str, detail: &str, icon: Option<&[u32; 1024]>) {
    let title: String = name.trim().trim_end_matches('.').chars().take(31).collect();
    let detail = detail
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(40)
        .collect();
    let memory = yarixos_rt::sysinfo::system()
        .map(|s| format!("{} KB free", s.free_ram / 1024))
        .unwrap_or_else(|_| "Unavailable".into());
    let mut area = WidgetId::NONE;
    if let Ok(mut win) = WindowSession::open(
        &WindowOptions::new(&format!("About {title}"), 520, 318).fixed(),
        |ui, cx| {
            style(ui, true, true);
            ui.build(|b| {
                b.canvas(Color::WHITE)
                    .fill()
                    .on_event(Message::Canvas)
                    .bind(&mut area);
            });
            ui.on_key(|k, _, _| matches!(k, Key::Enter | Key::Escape).then_some(Message::Close));
            About {
                cx: cx.clone(),
                area,
                title,
                detail,
                memory,
                icon: icon.map(|i| alloc::boxed::Box::new(*i)),
            }
        },
    ) {
        if let Some(i) = icon {
            let _ = win.set_icon(i);
        }
        let _ = win.pump(None, |_| false);
    }
}

#[derive(Clone)]
enum HelpMsg {
    Find,
    Close,
}
struct Viewer {
    cx: Context<HelpMsg>,
    area: WidgetId,
    find: WidgetId,
    next: usize,
}
impl App for Viewer {
    type Msg = HelpMsg;
    fn update(&mut self, ui: &mut Ui<HelpMsg>, msg: HelpMsg) {
        if matches!(msg, HelpMsg::Close) {
            self.cx.quit(0);
            return;
        }
        let key = ui.text(self.find).trim();
        if key.is_empty() {
            ui.focus(self.find);
            return;
        }
        let text = ui.text(self.area);
        let find = |s: &str| {
            s.as_bytes()
                .windows(key.len())
                .position(|v| v.eq_ignore_ascii_case(key.as_bytes()))
        };
        if let Some(at) = text
            .get(self.next..)
            .and_then(find)
            .map(|n| n + self.next)
            .or_else(|| find(text))
        {
            self.next = at + key.len();
            ui.select_text(self.area, at..self.next);
            ui.focus(self.area);
        }
    }
}
pub fn help(dir: &str, requested: &str, exe: &str) -> bool {
    // Match only regular sibling HLP files. Never join a guest path to the host path.
    let leaf = requested
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .split('>')
        .next()
        .unwrap_or("");
    let stem = exe.rsplit_once('.').map_or(exe, |p| p.0);
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut names = entries
        .take(512)
        .flatten()
        .filter(|e| e.is_file() && e.name.to_ascii_uppercase().ends_with(".HLP"))
        .map(|e| e.name)
        .collect::<Vec<_>>();
    names.sort();
    let Some(name) = names
        .iter()
        .find(|n| n.eq_ignore_ascii_case(leaf))
        .or_else(|| {
            names
                .iter()
                .find(|n| n[..n.len() - 4].eq_ignore_ascii_case(stem))
        })
        .or_else(|| {
            if names.len() == 1 {
                names.first()
            } else {
                None
            }
        })
    else {
        return false;
    };
    let Some(text) =
        install::read(&format!("{dir}/{name}"), 4194304).and_then(|b| yarixos_w16::help::text(&b))
    else {
        return false;
    };
    yarixos_app::run(
        WindowOptions::new(&format!("Help — {name}"), 680, 500),
        |ui, cx| {
            style(ui, true, true);
            let (mut area, mut find) = (WidgetId::NONE, WidgetId::NONE);
            ui.build(|b| {
                b.column().fill().padding(8).spacing(6).children(|b| {
                    b.row().spacing(6).children(|b| {
                        b.text_field("").fill().bind(&mut find);
                        b.button("Find next")
                            .default_button()
                            .on_click(HelpMsg::Find);
                        b.button("Close").on_click(HelpMsg::Close);
                    });
                    b.text_area(text.trim())
                        .read_only(true)
                        .wrap(true)
                        .fill()
                        .bind(&mut area);
                });
            });
            ui.focus(find);
            ui.on_key(|k, _, _| match k {
                Key::Escape => Some(HelpMsg::Close),
                Key::F(3) => Some(HelpMsg::Find),
                _ => None,
            });
            Viewer {
                cx: cx.clone(),
                area,
                find,
                next: 0,
            }
        },
    ) == 0
}
