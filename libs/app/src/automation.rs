//! Per-instance scripting endpoint. Only clients with AUTOMATE may connect.
use alloc::{format, string::String, vec::Vec};
use yarixos_rt::{
    Error,
    abi::{WaitItem, signals},
    channel::Channel,
    handle::wait_item,
    service,
};
use yarixos_ui::{App, Ui};

pub(crate) const MAX_CLIENTS: usize = 8;
struct Client {
    ch: Channel,
    waiting: Option<(String, String)>,
}
pub(crate) struct Server {
    listener: service::Listener,
    clients: Vec<Client>,
    pub title: String,
    name: String,
}

impl Server {
    pub fn open(o: &crate::WindowOptions) -> Option<Self> {
        let bundle_mode = yarixos_rt::env::var("YARIX_FUNCTIONS");
        yarixos_rt::env::remove_var("YARIX_FUNCTIONS");
        if !o.open_functions || bundle_mode.as_deref() == Some("closed") {
            return None;
        }
        let listener = service::register(&format!("ys.{}", yarixos_rt::process::pid())).ok()?;
        Some(Self {
            listener,
            clients: Vec::new(),
            title: o.title.clone(),
            name: o.app_name.clone(),
        })
    }
    pub fn watch(&self, items: &mut Vec<WaitItem>) {
        items.push(wait_item(&self.listener, signals::READABLE));
        for client in &self.clients {
            items.push(wait_item(
                &client.ch,
                signals::PEER_CLOSED | signals::READABLE,
            ))
        }
    }
    pub fn service<A: App>(
        &mut self,
        ui: &mut Ui<A::Msg>,
        app: &mut A,
        now: u64,
        focused: bool,
    ) -> bool {
        let mut handled = false;
        if let Ok((ch, _)) = self.listener.try_accept() {
            if self.clients.len() < MAX_CLIENTS {
                self.clients.push(Client { ch, waiting: None })
            }
        }
        self.clients.retain_mut(|client| {
            match client.step(ui, app, now, &self.title, &self.name, focused) {
                Ok(replied) => {
                    handled |= replied;
                    true
                }
                Err(_) => false,
            }
        });
        handled
    }
}

impl Client {
    /// Serve one request per turn. A pending condition is rechecked after local UI events.
    fn step<A: App>(
        &mut self,
        ui: &mut Ui<A::Msg>,
        app: &mut A,
        now: u64,
        title: &str,
        app_name: &str,
        focused: bool,
    ) -> yarixos_rt::Result<bool> {
        let mut bytes = Vec::new();
        let mut handles = Vec::new();
        match self.ch.read(&mut bytes, &mut handles) {
            Err(Error::SHOULD_WAIT) if self.waiting.is_none() => return Ok(false),
            Err(Error::SHOULD_WAIT) => {}
            Ok(()) if self.waiting.is_some() || bytes.len() > 8192 || !handles.is_empty() => {
                return Err(Error::INVALID);
            }
            result => result?,
        }
        let (op, arg) = match &self.waiting {
            Some((op, selector)) => (op.as_str(), selector.as_str()),
            None => {
                let request = core::str::from_utf8(&bytes).map_err(|_| Error::INVALID)?;
                request.split_once('\t').unwrap_or((request, ""))
            }
        };
        let pending = match op {
            "wait_title" => !title.contains(arg),
            "wait_item" => !app.script_item(ui, arg),
            "wait" => !ui.script_widget_present(arg).unwrap_or(true),
            _ => false,
        };
        if pending {
            if self.waiting.is_none() {
                self.waiting = Some((op.into(), arg.into()));
            }
            return Ok(false);
        }
        let result = match op {
            "wait_title" | "window" => Ok(title.into()),
            "wait_item" => Ok(String::new()),
            "app" => Ok(app_name.into()),
            "focused" => Ok(if focused { "yes" } else { "no" }.into()),
            "inspect" => Ok(format!(
                "window {title:?}\ninspect(), title(), close(), click(widget), click_at(x,y), press(key), type(text), read(widget), state(widget), wait(widget)\n{}\n{}",
                app.script_functions(),
                ui.inspect_widgets()
            )),
            "call" => {
                let (name, value) = arg.split_once('\t').unwrap_or((arg, ""));
                if ui.modal_open() {
                    Err("dialog is open")
                } else {
                    app.script_call(ui, name, value)
                }
            }
            _ => ui.script_action(app, op, arg, now),
        };
        self.waiting = None;
        let reply = match result {
            Ok(s) if s.len() < 65535 => format!("+{s}"),
            Ok(_) => "-result too large".into(),
            Err(e) => format!("-{e}"),
        };
        self.ch.write(reply.as_bytes(), &mut Vec::new())?;
        Ok(true)
    }
}
