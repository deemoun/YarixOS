//! Directory bundles. A launcher supplies settings and resource locations to the child.
use crate::{
    Error, Result, fs,
    process::{Command, Process},
};
use alloc::{format, string::String};

pub const SYSTEM: &str = "/Applications";
pub const INSTALLED: &str = "/data/Applications";
pub const SETTINGS_ENV: &str = "YARIX_APP_SETTINGS";

pub struct Bundle {
    pub id: String,
    pub name: String,
    pub icon: String,
    entry: String,
    root: String,
    settings: String,
    terminal: bool,
    pub open_functions: bool,
}

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('.')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

impl Bundle {
    pub fn load(root: &str) -> Result<Self> {
        let path = fs::path::join(root, "app.json");
        let file = fs::File::open(&path)?;
        let len = file.metadata()?.len();
        if len > 4096 {
            return Err(Error::TOO_BIG);
        }
        let mut bytes = alloc::vec![0; len as usize];
        file.read_exact(&mut bytes)?;
        let json = vibe_json::parse(&bytes).map_err(|_| Error::INVALID)?;
        let get = |key| {
            json.get(key)
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .ok_or(Error::INVALID)
        };
        let id = get("id")?;
        if !valid_id(id) {
            return Err(Error::INVALID);
        }
        let entry = get("entry")?;
        if entry.split('/').any(|p| matches!(p, "" | "." | "..")) {
            return Err(Error::INVALID);
        }
        let terminal = match get("kind")? {
            "gui" => false,
            "terminal" => true,
            _ => return Err(Error::INVALID),
        };
        let settings = if fs::metadata(root)?.read_only() {
            format!("/data/AppSettings/{id}")
        } else {
            fs::path::join(root, "Settings")
        };
        let open_functions = match json.get("functions").map(|v| v.as_str()) {
            None | Some(Some("closed")) => false,
            Some(Some("open")) if !terminal => true,
            _ => return Err(Error::INVALID),
        };
        Ok(Self {
            id: id.into(),
            open_functions,
            name: get("name")?.into(),
            icon: get("icon")?.into(),
            entry: fs::path::join(root, entry),
            root: root.into(),
            settings,
            terminal,
        })
    }

    pub fn executable(&self) -> &str {
        &self.entry
    }

    pub fn launch(&self) -> Result<Process> {
        self.command().spawn()
    }

    pub(crate) fn command(&self) -> Command<'_> {
        let command = if self.terminal {
            Command::new("/bin/terminal").arg(&self.entry)
        } else {
            Command::new(&self.entry)
        };
        command
            .env(SETTINGS_ENV, &self.settings)
            .env("YARIX_APP_ROOT", &self.root)
            .env(
                "YARIX_FUNCTIONS",
                if self.open_functions {
                    "open"
                } else {
                    "closed"
                },
            )
    }
}
