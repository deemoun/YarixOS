//! Tray volume picker. The selected mount ID ties confirmation to the original medium.
use alloc::{format, string::String, vec::Vec};
use yarix_sdk::{
    prelude::*,
    ui::{ListItem, VecModel},
};
use yarixos_app::dialogs::{DialogMsg, Dialogs, MessageBox};
use yarixos_rt::{Handle, fs, process};

#[derive(Clone)]
enum Msg {
    Select(usize),
    Ask,
    Answer(Option<usize>),
    Close,
    Dialog(DialogMsg),
    Dismiss,
}
impl From<DialogMsg> for Msg {
    fn from(value: DialogMsg) -> Self {
        Self::Dialog(value)
    }
}
struct Picker {
    dialogs: Dialogs<Msg>,
    volumes: Vec<(String, fs::FsStats)>,
    choice: Option<usize>,
    button: WidgetId,
    authority: Option<Handle>,
}
impl App for Picker {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Select(i) => {
                self.choice = Some(i);
                ui.set_enabled(self.button, i < self.volumes.len());
            }
            Msg::Ask => {
                let Some((path, _)) = self.choice.and_then(|i| self.volumes.get(i)) else {
                    return;
                };
                self.dialogs.message(
                    ui,
                    MessageBox::new(
                        "Eject drive?",
                        &format!(
                            "Eject the drive containing {path}? All its mounted volumes will close."
                        ),
                    )
                    .button("Eject drive")
                    .cancel("Cancel"),
                    Msg::Answer,
                );
            }
            Msg::Answer(Some(0)) => {
                let Some((_, volume)) = self.choice.and_then(|i| self.volumes.get(i)) else {
                    return;
                };
                let result = self
                    .authority
                    .as_ref()
                    .ok_or(yarixos_rt::Error::ACCESS)
                    .and_then(|cap| yarixos_rt::sys::media_eject(cap.raw(), volume.fs_id));
                match result {
                    Ok(()) => ui.close(),
                    Err(e) => self.dialogs.message(
                        ui,
                        MessageBox::new("Could not eject drive", &format!("{e:?}")).button("OK"),
                        |_| Msg::Dismiss,
                    ),
                }
            }
            Msg::Dialog(m) => self.dialogs.update(ui, m),
            Msg::Close => ui.close(),
            _ => {}
        }
    }
}
pub(super) fn run_picker() -> i32 {
    let volumes = fs::media_volumes();
    run(
        WindowOptions::new("Eject drive", 440, 280).app("Eject drive", Icon::Eject),
        move |ui, _| {
            let mut button = WidgetId::NONE;
            let items = volumes
                .iter()
                .map(|(path, s)| ListItem::new(&format!("{}   {}", s.name, path)))
                .collect();
            ui.build(|b| {
                b.column().fill().padding(14).spacing(10).children(|b| {
                    b.heading(if volumes.is_empty() {
                        "No mounted media"
                    } else {
                        "Select a volume to eject its drive"
                    });
                    b.list(VecModel { items }).fill().on_select(Msg::Select);
                    b.row().spacing(8).children(|b| {
                        b.button("Cancel").on_click(Msg::Close);
                        b.button("Eject…").on_click(Msg::Ask).bind(&mut button);
                    });
                });
            });
            ui.set_enabled(button, false);
            Picker {
                dialogs: Dialogs::new(),
                volumes,
                choice: None,
                button,
                authority: process::take_startup_handle_of_type(yarixos_rt::abi::obj::RESOURCE),
            }
        },
    )
}
