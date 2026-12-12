//! Desktop activation of a Linux command that takes an input file.
use alloc::{format, string::String};
use yarixos_app::dialogs::{DialogMsg, Dialogs, FileDialog};
use yarixos_rt::bundle::Bundle;
use yarix_sdk::prelude::*;

#[derive(Clone)]
enum Msg {
    Save(&'static str),
    Open,
    Chosen(Option<String>),
    Dialog(DialogMsg),
}

impl From<DialogMsg> for Msg {
    fn from(msg: DialogMsg) -> Self {
        Self::Dialog(msg)
    }
}

struct Picker {
    bundle: Bundle,
    root: String,
    dialogs: Dialogs<Msg>,
    status: WidgetId,
    args: WidgetId,
}

impl App for Picker {
    type Msg = Msg;
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Save(mode) => {
                let args = String::from(ui.text(self.args));
                if let Err(e) = super::configure(&self.bundle, &self.root, mode, &args) {
                    ui.set_text(self.status, &format!("Could not save launch options ({e})"));
                } else if mode == "file" {
                    self.update(ui, Msg::Open);
                } else {
                    match self.bundle.launch_with_args(args.lines()) {
                        Ok(_) => ui.close(),
                        Err(e) => ui.set_text(self.status, &format!("Could not launch ({e})")),
                    }
                }
            }
            Msg::Open => self.dialogs.file(
                ui,
                FileDialog::open()
                    .dir("/data/home")
                    .title(&format!("Open file in {}", self.bundle.name)),
                Msg::Chosen,
            ),
            Msg::Chosen(None) => ui.close(),
            Msg::Chosen(Some(path)) => match self.bundle.open_document(&path) {
                Ok(_) => ui.close(),
                Err(e) => ui.set_text(self.status, &format!("Could not open {path} ({e})")),
            },
            Msg::Dialog(m) => self.dialogs.update(ui, m),
        }
    }
}

pub fn run_picker(root: &str, pick: bool) -> i32 {
    let Ok(bundle) = Bundle::load(root) else {
        return 1;
    };
    let root = String::from(root);
    run(
        WindowOptions::new(&bundle.name, 640, 450).open_functions(),
        move |ui, _| {
            let mut status = WidgetId::NONE;
            let mut args = WidgetId::NONE;
            let (_, saved) = bundle.launch_options();
            ui.build(|b| {
                b.column().fill().padding(12).children(|b| {
                    b.label("Arguments (one per line)");
                    b.text_area(&saved).fill().bind(&mut args);
                    b.button("Choose a file…").on_click(Msg::Save("file"));
                    b.button("Run with arguments")
                        .on_click(Msg::Save("arguments"));
                    b.button("Start interactively")
                        .on_click(Msg::Save("interactive"));
                    b.label("").bind(&mut status);
                });
            });
            let mut app = Picker {
                root,
                bundle,
                dialogs: Dialogs::new(),
                args,
                status,
            };
            if pick {
                app.update(ui, Msg::Open);
            }
            app
        },
    )
}
