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
    linux: bool,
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
        let json = yarixos_json::parse(&bytes).map_err(|_| Error::INVALID)?;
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
            "terminal" | "linux" => true,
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
            linux: get("kind")? == "linux",
        })
    }

    pub fn executable(&self) -> &str {
        &self.entry
    }

    pub fn launch(&self) -> Result<Process> {
        if self.linux {
            let (mode, args) = self.launch_options();
            match mode.as_str() {
                "interactive" => return self.launch_with_args(args.lines()),
                "file" => return Command::new("/bin/appctl").args(["pick-file", &self.root]).spawn(),
                _ => return Command::new("/bin/appctl").args(["launch-options", &self.root]).spawn(),
            }
        }
        self.command().spawn()
    }

    /// A missing preference opens the configuration window on first desktop launch.
    pub fn launch_options(&self) -> (String, String) {
        let data = fs::read_to_string(&fs::path::join(&self.settings, "linux-launch")).unwrap_or_default();
        let (mode, args) = data.split_once('\n').unwrap_or(("", ""));
        (mode.into(), args.into())
    }

    pub fn save_launch_options(&self, mode: &str, args: &str) -> Result<()> {
        if !self.linux || !matches!(mode, "interactive" | "file" | "arguments") || args.len() > 4096 || args.contains('\0') {
            return Err(Error::INVALID);
        }
        fs::write_atomic(&fs::path::join(&self.settings, "linux-launch"), format!("{mode}\n{args}"))
    }

    pub fn open_document(&self, path: &str) -> Result<Process> {
        let (_, args) = self.launch_options();
        self.launch_with_args(args.lines().chain(core::iter::once(path)))
    }

    /// Launch with arguments following the manifest entry point.
    pub fn launch_with_args<'a>(&self, args: impl IntoIterator<Item = &'a str>) -> Result<Process> {
        self.command().args(args).spawn()
    }

    pub(crate) fn command(&self) -> Command<'_> {
        let command = if self.linux {
            Command::new("/bin/terminal")
                .args(["--hold", "/bin/linuxrun", "/linux/bin/env"])
                .arg(&format!("LD_LIBRARY_PATH={}/lib:/linux/lib", self.root))
                .arg(&self.entry)
        } else if self.terminal {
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
