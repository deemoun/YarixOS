//! Keep the guest modeless transport alive across WM_COMMAND calls. Native
//! paths are granted by the picker or CLI, and never copied to guest memory.
use super::*;
use yarix_sdk::media::{Playback, eq::Mix};
use yarixos_app::dialogs::{DialogMsg, Dialogs, FileDialog};
#[derive(Clone)]
pub enum Msg {
    Dialog(DialogMsg),
    Open,
    Picked(Option<String>),
    Control(u16),
    End(u64, Result<(), &'static str>),
    Tick,
    Toggle,
}
impl From<DialogMsg> for Msg {
    fn from(m: DialogMsg) -> Self {
        Self::Dialog(m)
    }
}
pub struct Transport {
    cx: Context<Msg>,
    dialogs: Dialogs<Msg>,
    file: Option<String>,
    player: Option<Playback>,
    timer: Option<yarix_sdk::SourceId>,
    generation: u64,
    command: Option<u16>,
    status: WidgetId,
    name: WidgetId,
    state: &'static str,
}
impl Transport {
    fn stop(&mut self) {
        self.generation += 1;
        self.player = None;
        self.state = "Stopped";
        if let Some(timer) = self.timer.take() {
            self.cx.cancel(timer)
        }
    }
    fn play(&mut self) {
        if let Some(p) = &self.player {
            p.set_paused(false);
            self.state = "Playing";
            return;
        }
        self.stop();
        let Some(path) = &self.file else { return };
        let id = self.generation;
        match Playback::start(&self.cx, path, 0, Mix::default(), move |result| {
            Msg::End(id, result)
        }) {
            Ok(player) => {
                self.player = Some(player);
                self.state = "Playing";
                self.timer = Some(self.cx.every_visible(250, Msg::Tick));
            }
            Err(_) => self.state = "Could not start playback",
        }
    }
    fn refresh(&self, ui: &mut Ui<Msg>) {
        let file = self
            .file
            .as_deref()
            .and_then(|s| s.rsplit('/').next())
            .unwrap_or("Open a WAV file");
        ui.set_text(self.name, file);
        let text = if let Some(p) = &self.player {
            let s = p.state();
            let t = s.frames / 48000;
            alloc::format!(
                "{}    {:02}:{:02} / {:02}:{:02}",
                self.state,
                t / 60,
                t % 60,
                s.seconds / 60,
                s.seconds % 60
            )
        } else {
            self.state.into()
        };
        ui.set_text(self.status, &text)
    }
}
impl App for Transport {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Dialog(d) => {
                self.dialogs.update(ui, d);
                return;
            }
            Msg::Open | Msg::Control(23) if self.file.is_none() || matches!(msg, Msg::Open) => {
                self.dialogs.file(
                    ui,
                    FileDialog::open()
                        .title("Open waveform")
                        .filter("WAV audio", &["wav"]),
                    Msg::Picked,
                );
                return;
            }
            Msg::Picked(Some(path)) => {
                self.stop();
                self.file = Some(path);
                self.play();
                self.command = Some(23)
            }
            Msg::Toggle => {
                let pause = self.player.as_ref().is_some_and(|p| !p.state().paused);
                self.update(ui, Msg::Control(if pause { 24 } else { 23 }));
                return;
            }
            Msg::Control(id) => {
                match id {
                    23 => self.play(),
                    24 => {
                        if let Some(p) = &self.player {
                            let pause = !p.state().paused;
                            p.set_paused(pause);
                            self.state = if pause { "Paused" } else { "Playing" }
                        }
                    }
                    25 | 2 => self.stop(),
                    28 => {
                        self.stop();
                        self.file = None
                    }
                    _ => {}
                }
                self.command = Some(id);
            }
            Msg::End(id, r) if id == self.generation => {
                self.stop();
                self.state = r.err().unwrap_or("Finished")
            }
            Msg::Tick => {}
            _ => return,
        }
        self.refresh(ui);
    }
}
pub fn present(
    session: &mut Option<WindowSession<Transport>>,
    t: &yarixos_w16::Template,
    classic: bool,
    initial: Option<String>,
) -> Result<u16, Error> {
    if session.is_none() {
        *session = Some(
            WindowSession::open(&WindowOptions::new("Media Player", 460, 136), |ui, cx| {
                style(ui, classic, false);
                let (mut status, mut name) = (WidgetId::NONE, WidgetId::NONE);
                ui.build(|b| {
                    b.column().fill().padding(10).spacing(8).children(|b| {
                        b.label("Open a WAV file").bind(&mut name);
                        b.label("Stopped").bind(&mut status);
                        b.row().spacing(6).children(|b| {
                            b.button("Open...").on_click(Msg::Open);
                            for c in &t.controls {
                                if matches!(c.id, 23 | 24 | 25 | 28) {
                                    b.button(&c.text).on_click(Msg::Control(c.id));
                                }
                            }
                        });
                    });
                });
                ui.on_close_requested(Msg::Control(2));
                ui.on_key(|key, m, _| match key {
                    Key::Char('o') if m.ctrl => Some(Msg::Open),
                    Key::Char(' ') => Some(Msg::Toggle),
                    Key::Escape => Some(Msg::Control(25)),
                    _ => None,
                });
                let mut app = Transport {
                    cx: cx.clone(),
                    dialogs: Dialogs::new(),
                    file: initial,
                    player: None,
                    timer: None,
                    generation: 0,
                    command: None,
                    status,
                    name,
                    state: "Stopped",
                };
                if app.file.is_some() {
                    app.play()
                }
                app.refresh(ui);
                app
            })
            .map_err(|_| Error::UnsupportedWindow)?,
        )
    }
    let w = session.as_mut().ok_or(Error::UnsupportedWindow)?;
    if w.pump(None, |a| a.command.is_some())
        .map_err(|_| Error::UnsupportedWindow)?
        .is_some()
    {
        return Ok(2);
    }
    Ok(w.parts().1.command.take().unwrap_or(2))
}
