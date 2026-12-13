//! The compositor consumes input and covers the framebuffer while a gate is active.
use alloc::{format, string::String};
use subtle::ConstantTimeEq;
use yarixos_gfx::{Canvas, Color, Font, GlyphCache, Point, Rect, TextStyle, draw_text};
use yarixos_rt::{
    abi::identity::*,
    accounts::Catalog,
    env,
    fs::raw::{identity, snapshot},
    input::*,
    secret::SecretBuf,
};
#[allow(dead_code)]
#[path = "../../passwd/src/auth.rs"]
mod auth;
#[derive(PartialEq, Eq, Clone, Copy)]
enum Page {
    Desktop,
    Login,
    Lock,
    Manage,
    Logout,
    Setup,
    Permissions,
}
pub struct Session {
    page: Page,
    mods: Modifiers,
    uid: u32,
    name: String,
    secret: SecretBuf,
    password: bool,
    action: usize,
    status: &'static str,
    font: &'static Font<'static>,
    cache: GlyphCache,
    pub logout: bool,
    listing: String,
    app: usize,
    policy: u32,
    pub isolated: Option<(&'static str,u32)>,
}
const APPS: [(&str,&str);3] = [
    ("Calculator","/bin/calc"), ("Counter","/bin/counter"), ("Lights Out","/bin/lightsout")
];
const ACTIONS: [(&str, &str); 6] = [
    ("useradd", "Create user"),
    ("userdel", "Remove user"),
    ("groupadd", "Create group"),
    ("groupdel", "Remove group"),
    ("sudoers allow", "Allow sudo"),
    ("sudoers deny", "Revoke sudo"),
];
impl Session {
    pub fn new(font: &'static Font<'static>) -> Self {
        let uid = auth::uid().unwrap_or(1000);
        let forced = yarixos_rt::process::args().any(|s| s == "--login");
        let required = snapshot("accounts list").is_ok_and(|v| v.split(|c| *c == 10).any(|l| l == b"login required"));
        let page = if forced || required { Page::Login } else { Page::Desktop };
        Self {
            page,
            mods: Modifiers::default(),
            uid,
            name: String::new(),
            secret: SecretBuf::with_capacity(128),
            password: false,
            action: 0,
            status: "",
            font,
            cache: GlyphCache::new(65536),
            logout: false,
            listing: String::new(),
            app: 0,
            policy: 0,
            isolated: None,
        }
    }
    pub fn active(&self) -> bool {
        self.page != Page::Desktop
    }
    fn refresh(&mut self) {
        self.listing.clear();
        if let Ok(db) = snapshot("accounts list") {
            for line in String::from_utf8_lossy(&db).lines().filter(|l| l.starts_with("u ")) {
                if let Some(user) = line.split_whitespace().nth(2) {
                    if self.listing.len() + user.len() > 46 {
                        self.listing.push_str(" ...");
                        break;
                    }
                    self.listing.push_str(user);
                    self.listing.push_str("   ");
                }
            }
        }
    }
    fn verify(&mut self, id: u32) -> bool {
        let ok = auth::get(id).is_ok_and(|stored| {
            if stored == [0; 48] {
                return false;
            }
            let mut candidate = stored;
            auth::derive(&self.secret, &mut candidate).is_ok() && bool::from(candidate.ct_eq(&stored))
        });
        self.secret.clear();
        ok
    }
    fn commit(&mut self) {
        if self.page == Page::Logout {
            self.logout = true;
            return;
        }
        if self.page == Page::Setup {
            self.page = Page::Desktop;
            return;
        }
        if !self.password {
            self.password = true;
            return;
        }
        let cat = Catalog::load();
        let target = match self.page {
            Page::Lock => Some(self.uid),
            Page::Manage => Some(0),
            _ => cat
                .id(&self.name, false)
                .filter(|id| cat.name(*id, false).is_some() && matches!(*id, 1000 | 1002..=65533)),
        };
        let Some(uid) = target.filter(|id| self.verify(*id)) else {
            self.secret.clear();
            self.status = "Check the account and password.";
            return;
        };
        if self.page == Page::Manage {
            let cmd = format!("gui-admin {} {}", ACTIONS[self.action].0, self.name);
            self.status = if !self.name.is_empty() && !self.name.contains(char::is_whitespace) && snapshot(&cmd).is_ok()
            {
                "Saved. Use passwd to set a new user's password."
            } else {
                "Could not save. Check the account or group."
            };
            self.refresh();
            self.name.clear();
            self.password = false;
            return;
        }
        if self.page == Page::Login {
            if identity(SWITCH, uid as _, 0).is_err() {
                self.status = "Login unavailable";
                return;
            }
            self.uid = uid;
            let home = cat.home(uid);
            let _ = env::set_var("HOME", &home);
            let _ = env::set_var("USER", cat.name(uid, false).unwrap_or("user"));
            let _ = env::set_current_dir(&home);
        }
        self.page = Page::Desktop;
    }
    fn choose(&mut self, app: usize) {
        self.app = app;
        self.policy = yarixos_rt::sandbox::default_for(APPS[app].1).unwrap_or(0);
    }
    fn permissions(&mut self, code:u16) {
        use yarixos_rt::abi::sandbox::*;
        match code {
            KEY_ESC => self.page = Page::Desktop,
            105 => self.choose((self.app + APPS.len()-1)%APPS.len()),
            106 => self.choose((self.app+1)%APPS.len()),
            49 => self.policy ^= NETWORK,
            32 => self.policy ^= DATA,
            50 => self.policy ^= (64 ^ 32) << 8,
            46 => self.policy ^= 30 << 16,
            KEY_ENTER if valid(self.policy) => {
                self.isolated = Some((APPS[self.app].1,self.policy));
                self.page = Page::Desktop;
            }
            _=>{}
        }
    }
    pub fn consume(&mut self, e: &InputEvent) -> bool {
        self.mods.update(e);
        if e.ev_type != EV_KEY || e.value != KEY_PRESSED {
            return self.active();
        }
        if !self.active() {
            if !self.mods.ctrl || !self.mods.alt {
                return false;
            }
            self.page = match e.code {
                31 => { self.choose(0); Page::Permissions },
                30 => Page::Manage,
                38 | 16 if !auth::get(self.uid).is_ok_and(|v| v != [0; 48]) => Page::Setup,
                38 => Page::Lock,
                16 => Page::Logout,
                _ => return false,
            };
            self.status = "";
            self.name.clear();
            self.secret.clear();
            self.password = self.page == Page::Lock;
            if self.page == Page::Manage {
                self.refresh()
            }
            return true;
        }
        if self.page == Page::Permissions {
            self.permissions(e.code);
            return true;
        }
        match e.code {
            KEY_ESC if !matches!(self.page, Page::Lock | Page::Login) => {
                self.secret.clear();
                self.page = Page::Desktop;
            }
            KEY_TAB if matches!(self.page, Page::Manage | Page::Login) => {
                self.password = !self.password;
                self.secret.clear();
            }
            105 | 106 if self.page == Page::Manage => {
                self.action = (self.action + if e.code == 105 { ACTIONS.len() - 1 } else { 1 }) % ACTIONS.len();
                self.status = "";
            }
            KEY_ENTER => self.commit(),
            KEY_BACKSPACE => {
                if self.password {
                    self.secret.pop();
                } else {
                    self.name.pop();
                }
            }
            code => {
                if let Some(c) = char_for_key(code, &self.mods).filter(|c| !c.is_control()) {
                    if self.password {
                        if self.secret.len() < 128 {
                            let _=self.secret.push(&[c as u8]);
                        }
                    } else if self.name.len() < 30 && c.is_ascii() {
                        self.name.push(c)
                    }
                }
            }
        }
        true
    }
    pub fn paint(&mut self, c: &mut Canvas<'_>, w: i32, h: i32) {
        if !self.active() {
            return;
        }
        let x = (w - 520) / 2;
        let y = (h - 342) / 2;
        c.fill_rect_copy(Rect::new(0, 0, w, h), Color(0xff102337));
        c.fill_rounded_rect(Rect::new(x, y, 520, 342), 18.0, Color(0xff1c364e));
        let mut line = |dy: i32, size: f32, s: &str, ink: u32| {
            draw_text(
                c,
                &mut self.cache,
                &TextStyle::new(self.font, size, Color(ink)),
                Point::new(x + 32, y + dy),
                s,
            );
        };
        let title = match self.page {
            Page::Permissions => "App permissions",
            Page::Manage => "Accounts",
            Page::Login => "Sign in",
            Page::Lock => "Desktop locked",
            Page::Logout => "End this session?",
            _ => "Set a password first",
        };
        line(41, 15., "Y A R I X   /   SESSION", 0xff71dec8);
        line(84, 30., title, 0xffffffff);
        if self.page == Page::Permissions {
            use yarixos_rt::abi::sandbox::*;
            let p=self.policy;
            line(120,20.,&format!("‹   {}   ›     (left / right)",APPS[self.app].0),0xff71dec8);
            line(153,17.,&format!("D    /data     {}       N    Network     {}",if p&DATA!=0{"read only"}else{"blocked"},if p&NETWORK!=0{"on"}else{"off"}),0xffd3e4f0);
            line(185,17.,&format!("M    Allocation     {} MiB       C    CPU     {}",(p>>8)&255,if p>>16==0{"unlimited"}else{"30 s"}),0xffd3e4f0);
            line(219,16.,"Desktop and fonts allowed. Child processes blocked.",0xffd3e4f0);
            line(260,15.,"Changes apply to this launch only.",0xffffca91);
            line(306,16.,"Enter to launch      Esc to cancel",0xff71dec8);
            return;
        }
        if self.page == Page::Setup {
            line(148, 18., "Run passwd in Terminal to enable locking.", 0xffd3e4f0);
            line(288, 15., "Enter to return", 0xff71dec8);
            return;
        }
        if self.page == Page::Logout {
            line(148, 18., "Open windows will close. Save your work first.", 0xffd3e4f0);
            line(288, 15., "Enter to log out     Esc to cancel", 0xff71dec8);
            return;
        }
        if self.page == Page::Manage {
            line(116, 15., &self.listing, 0xffd3e4f0);
            line(
                149,
                19.,
                &format!("‹   {}   ›    (left / right)", ACTIONS[self.action].1),
                0xff71dec8,
            );
        }
        let name = if self.page == Page::Lock {
            format!("Account     {}", Catalog::load().name(self.uid, false).unwrap_or("?"))
        } else {
            format!("Name          {}", self.name)
        };
        line(186, 19., &name, if self.password { 0xffbed1df } else { 0xff71dec8 });
        let prompt = if self.page == Page::Manage {
            "Root password"
        } else {
            "Password"
        };
        line(
            224,
            19.,
            &format!("{prompt}    {}", "•".repeat(self.secret.len().min(20))),
            if self.password { 0xff71dec8 } else { 0xffbed1df },
        );
        line(264, 15., self.status, 0xffffca91);
        line(
            310,
            15.,
            match self.page {
                Page::Manage => "Tab to change fields     Enter to save     Esc to close",
                Page::Lock => "Enter to unlock",
                _ => "Tab to change fields     Enter to sign in",
            },
            0xffbed1df,
        );
    }
}
