//! Widget inspection and input for open applications.
use crate::{App, Event, Key, Modifiers, MouseButton, Ui, widgets::Kind};
use alloc::string::String;
use core::fmt::Write;
use yarixos_gfx::Point;

fn role(k: &Kind) -> Option<&'static str> {
    Some(match k {
        Kind::Button(_) => "button",
        Kind::Label(_) => "label",
        Kind::Check(_) => "checkbox",
        Kind::Radio(_) => "radio",
        Kind::Slider(_) => "slider",
        Kind::Progress(_) => "progress",
        Kind::TextField(_) => "field",
        Kind::TextArea(_) => "editor",
        Kind::List(_) => "list",
        Kind::Segmented(_) => "segments",
        Kind::Dropdown(_) => "dropdown",
        Kind::Canvas(_) => "canvas",
        _ => return None,
    })
}

impl<M: Clone + 'static> Ui<M> {
    /// Script-visible widgets. IDs include the generation so rebuilt controls go stale.
    pub fn inspect_widgets(&self) -> String {
        let mut out = String::new();
        for (i, n) in self.core.nodes.iter().enumerate() {
            if !n.alive || !self.core.shown(i) {
                continue;
            }
            let Some(role) = role(&n.kind) else { continue };
            let text = n.kind.text().or(n.tooltip.as_deref()).unwrap_or("");
            let end = text.char_indices().nth(120).map_or(text.len(), |(i, _)| i);
            if let Some(id) = n.script_id {
                let _ = write!(out, "@{id} ");
            }
            let _ = writeln!(
                out,
                "#{}.{} {role} {:?}{}",
                i,
                n.generation,
                &text[..end],
                if self.core.enabled(i) {
                    ""
                } else {
                    " disabled"
                }
            );
            if out.len() > 48000 {
                out.push_str("…\n");
                break;
            }
        }
        out
    }

    fn script_widget(&self, selector: &str) -> Result<usize, &'static str> {
        let id = selector
            .strip_prefix('#')
            .and_then(|s| s.split_once('.'))
            .and_then(|(i, g)| Some((i.parse::<usize>().ok()?, g.parse::<u32>().ok()?)));
        let mut found = None;
        for (i, n) in self.core.nodes.iter().enumerate() {
            if !n.alive || !self.core.shown(i) || role(&n.kind).is_none() {
                continue;
            }
            let matches = if selector.starts_with('#') {
                id == Some((i, n.generation))
            } else if let Some(id) = selector.strip_prefix('@') {
                n.script_id == Some(id)
            } else {
                n.kind.text() == Some(selector) || n.tooltip.as_deref() == Some(selector)
            };
            if matches && found.replace(i).is_some() {
                return Err("ambiguous widget");
            }
        }
        found.ok_or("widget absent")
    }

    /// Checks a widget selector without waiting. Ambiguous selectors are errors.
    pub fn script_widget_present(&self, selector: &str) -> Result<bool, &'static str> {
        match self.script_widget(selector) {
            Ok(_) => Ok(true),
            Err("widget absent") => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Executes one toolkit operation through this window's normal input handlers.
    pub fn script_action<A: App<Msg = M>>(
        &mut self,
        app: &mut A,
        op: &str,
        arg: &str,
        now: u64,
    ) -> Result<String, &'static str> {
        match op {
            "inspect" => return Ok(self.inspect_widgets()),
            "click" | "read" | "state" | "wait" => {
                let i = self.script_widget(arg)?;
                if op == "wait" {
                    return Ok(String::new());
                }
                let n = &self.core.nodes[i];
                if op == "state" {
                    return Ok(match &n.kind {
                        Kind::Check(c) => alloc::format!("{}", c.checked),
                        Kind::Slider(s) => alloc::format!("{}", s.value),
                        Kind::List(l) => alloc::format!("{:?}", l.selection()),
                        Kind::Dropdown(d) => d.items.get(d.selected).cloned().unwrap_or_default(),
                        Kind::Segmented(d) => d.items.get(d.selected).cloned().unwrap_or_default(),
                        Kind::Radio(d) => d
                            .selected
                            .and_then(|i| d.items.get(i))
                            .cloned()
                            .unwrap_or_default(),
                        _ => return Err("widget has no selection or value"),
                    });
                }
                if op == "read" {
                    return Ok(n.kind.text().unwrap_or("").into());
                }
                self.core.layout();
                let n = &self.core.nodes[i];
                let r = n.rect.intersect(&n.clip);
                let pos = Point::new(r.x + r.w / 2, r.y + r.h / 2);
                if r.is_empty() || !self.core.enabled(i) || self.core.hit(pos) != i as u32 {
                    return Err("widget cannot receive a click");
                }
                self.dispatch(
                    app,
                    Event::PointerDown {
                        pos,
                        button: MouseButton::Left,
                        mods: Modifiers::NONE,
                    },
                    now,
                );
                self.dispatch(
                    app,
                    Event::PointerUp {
                        pos,
                        button: MouseButton::Left,
                    },
                    now,
                );
            }
            "click_at" => {
                let (x, y) = arg.split_once(',').ok_or("expected x,y")?;
                let pos = Point::new(
                    x.parse().map_err(|_| "bad x")?,
                    y.parse().map_err(|_| "bad y")?,
                );
                if pos.x < 0 || pos.y < 0 || pos.x >= self.core.size.w || pos.y >= self.core.size.h
                {
                    return Err("outside window");
                }
                self.dispatch(
                    app,
                    Event::PointerDown {
                        pos,
                        button: MouseButton::Left,
                        mods: Modifiers::NONE,
                    },
                    now,
                );
                self.dispatch(
                    app,
                    Event::PointerUp {
                        pos,
                        button: MouseButton::Left,
                    },
                    now,
                );
            }
            "close" => self.dispatch(app, Event::CloseRequested, now),
            "type" => {
                for c in arg.chars() {
                    self.dispatch(app, Event::Text(c), now)
                }
            }
            "press" => {
                let mut parts = arg.split('+').peekable();
                let mut mods = Modifiers::NONE;
                let key = loop {
                    let k = parts.next().ok_or("missing key")?;
                    if parts.peek().is_none() {
                        break match k {
                            "Enter" => Key::Enter,
                            "Esc" | "Escape" => Key::Escape,
                            "Tab" => Key::Tab,
                            "Home" => Key::Home,
                            "End" => Key::End,
                            "Left" => Key::Left,
                            "Right" => Key::Right,
                            "Up" => Key::Up,
                            "Down" => Key::Down,
                            "Backspace" => Key::Backspace,
                            "Delete" => Key::Delete,
                            _ if k.chars().count() == 1 => {
                                Key::Char(k.chars().next().unwrap().to_ascii_lowercase())
                            }
                            _ => return Err("unknown key"),
                        };
                    }
                    match k {
                        "Ctrl" => mods.ctrl = true,
                        "Alt" => mods.alt = true,
                        "Shift" => mods.shift = true,
                        "Logo" => mods.logo = true,
                        _ => return Err("unknown modifier"),
                    }
                };
                self.dispatch(app, Event::KeyDown { key, mods }, now);
                self.dispatch(app, Event::KeyUp { key, mods }, now);
            }
            _ => return Err("unknown widget operation"),
        }
        Ok(String::new())
    }
}
