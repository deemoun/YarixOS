#![no_std]
#![no_main]
extern crate alloc;
mod lang;
mod web;
use alloc::rc::Rc;
use core::cell::RefCell;
type WebPage = Rc<RefCell<web::Page>>;
use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt::Write;
use lang::{Atom, Base, Call, Line};
use yarixos_rt::abi::{limits, signals};
use yarixos_rt::handle::{wait_item, wait_many};
use yarixos_rt::{
    abi::obj,
    bundle::Bundle,
    channel::Channel,
    cli::Io,
    fs,
    handle::Handle,
    process, service, sysinfo,
    time::{Duration, Instant},
};
yarixos_rt::entry!(main);
type R<T> = Result<T, String>;
const HELP: &str = "ys FILE.ys | ys apps | ys windows | ys inspect APP|PID|--focused | ys call APP|PID FUNCTION [ARG]\n";
#[derive(Clone)]
enum Value {
    Page(WebPage),
    Link(WebPage, String),
    Window(u64),
    Item(u64, String),
    Text(String),
    Bool(bool),
}
struct Engine {
    authority: Option<Handle>,
    vars: BTreeMap<String, Value>,
}
fn bounded_file(path: &str, limit: usize) -> R<String> {
    let f = fs::File::open(path).map_err(|e| e.to_string())?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    if len > limit as u64 {
        return Err("file too large".into());
    }
    let mut data = alloc::vec![0;len as usize];
    f.read_exact(&mut data).map_err(|e| e.to_string())?;
    String::from_utf8(data).map_err(|_| "invalid UTF-8".into())
}
fn deadline() -> Instant {
    Instant::after(Duration::from_secs(5))
}
fn rpc(ch: &Channel, op: &str, arg: &str, end: Instant) -> R<String> {
    let data = format!("{op}\t{arg}");
    if data.len() > 8192 {
        return Err("request too large".into());
    }
    ch.write(data.as_bytes(), &mut Vec::new())
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    ch.recv(&mut buf, &mut Vec::new(), Some(end))
        .map_err(|e| e.to_string())?;
    let s = core::str::from_utf8(&buf).map_err(|_| "invalid reply")?;
    if let Some(s) = s.strip_prefix('+') {
        Ok(s.into())
    } else {
        Err(s.strip_prefix('-').unwrap_or("invalid reply").into())
    }
}
fn bundle(name: &str) -> R<Bundle> {
    let path = if name.starts_with('/') {
        name.into()
    } else {
        if name.contains('/') || name.is_empty() {
            return Err("expected bundle name or absolute path".into());
        }
        format!("/Applications/{name}.app")
    };
    Bundle::load(&path).map_err(|e| format!("{path}: {e}"))
}
impl Engine {
    fn authority(&self) -> R<&Handle> {
        self.authority
            .as_ref()
            .ok_or_else(|| "desktop automation permission required".into())
    }
    fn channel(&self, pid: u64) -> R<Channel> {
        service::script(pid, self.authority()?).map_err(|e| format!("window {pid}: {e}"))
    }
    fn send(&self, pid: u64, op: &str, arg: &str, end: Instant) -> R<String> {
        rpc(&self.channel(pid)?, op, arg, end)
    }
    fn launch(&self, name: &str) -> R<u64> {
        self.authority()?;
        let b = bundle(name)?;
        if !b.open_functions {
            return Err("app functions are closed".into());
        }
        let process = b.launch().map_err(|e| e.to_string())?;
        self.window(&process.pid().to_string(), "", deadline(), true)
    }
    fn windows(&self, name: &str, end: Instant) -> R<Vec<(u64, String)>> {
        let authority = self.authority()?;
        let mut out = Vec::new();
        for p in sysinfo::processes().map_err(|e| e.to_string())? {
            if let Ok(id) = name.parse::<u64>()
                && id != p.pid
            {
                continue;
            }
            if let Ok(ch) = service::script(p.pid, authority) {
                if !name.is_empty()
                    && name != "--focused"
                    && name.parse::<u64>().is_err()
                    && !rpc(&ch, "app", "", end)?.eq_ignore_ascii_case(name)
                    && !sysinfo::name_str(&p.name)
                        .rsplit('/')
                        .next()
                        .unwrap_or("")
                        .eq_ignore_ascii_case(name)
                {
                    continue;
                }
                if name == "--focused" && rpc(&ch, "focused", "", end)? != "yes" {
                    continue;
                }
                out.push((p.pid, rpc(&ch, "window", "", end)?))
            }
        }
        Ok(out)
    }
    fn window(&self, name: &str, title: &str, end: Instant, wait: bool) -> R<u64> {
        let watch = if wait {
            Some(service::watch_windows(self.authority()?).map_err(|e| e.to_string())?)
        } else {
            None
        };
        loop {
            let all = self.windows(name, end)?;
            let mut matched = all.iter().filter(|(_, t)| t.contains(title));
            if let Some((pid, _)) = matched.next() {
                if matched.next().is_some() {
                    return Err("ambiguous window; use its PID".into());
                }
                return Ok(*pid);
            }
            let w = watch.as_ref().ok_or("no matching open window")?;
            let mut pending = Vec::new();
            let mut items = alloc::vec![wait_item(w, signals::READABLE)];
            for (pid, _) in all {
                if items.len() == limits::WAIT_MANY_MAX {
                    return Err("too many windows; narrow the app selector".into());
                }
                let ch = self.channel(pid)?;
                ch.write(format!("wait_title\t{title}").as_bytes(), &mut Vec::new())
                    .map_err(|e| e.to_string())?;
                items.push(wait_item(&ch, signals::READABLE | signals::PEER_CLOSED));
                pending.push(ch);
            }
            wait_many(&mut items, Some(end)).map_err(|e| format!("waiting for {name}: {e}"))?;
            if items[0].observed != 0 {
                w.window_change(end).map_err(|e| e.to_string())?
            }
            // Recheck the entire snapshot, including ambiguity, after either wakeup.
        }
    }
    fn value(&self, atom: Atom) -> R<Value> {
        match atom {
            Atom::Literal(s) => Ok(Value::Text(s)),
            Atom::Variable(k) => self
                .vars
                .get(&k)
                .cloned()
                .ok_or_else(|| format!("unknown variable {k}")),
        }
    }
    fn scalar(&self, atom: Atom) -> R<String> {
        match self.value(atom)? {
            Value::Text(s) => Ok(s),
            Value::Window(pid) => Ok(pid.to_string()),
            Value::Bool(b) => Ok(b.to_string()),
            Value::Link(..) | Value::Page(_) | Value::Item(..) => Err("expected a scalar".into()),
        }
    }
    fn line(&mut self, l: Line) -> R<Option<String>> {
        let mut v = match l.base {
            Base::Function => None,
            Base::Value(atom) => Some(self.value(atom)?),
        };
        for Call { name, args } in l.calls {
            let args = args
                .into_iter()
                .map(|(k, a)| Ok((k, self.scalar(a)?)))
                .collect::<R<Vec<_>>>()?;
            let one = || -> R<&str> {
                match args.as_slice() {
                    [(k, v)] if k.is_empty() => Ok(v),
                    _ => Err(format!("{name} takes one argument")),
                }
            };
            let none = || {
                if args.is_empty() {
                    Ok(())
                } else {
                    Err(format!("{name} takes no arguments"))
                }
            };
            v = Some(match (v, name.as_str()) {
                (None, "web") => {
                    let target = one()?;
                    let page =
                        web::open_web(target).map_err(|e| format!("opening {target}: {e}"))?;
                    Value::Page(Rc::new(RefCell::new(page)))
                }
                (Some(Value::Page(p)), "link") => Value::Link(p, web::normalize(one()?)),
                (Some(Value::Link(p, label)), "click") => {
                    none()?;
                    let url = {
                        let page = p.borrow();
                        let mut matches = page.links.iter().filter(|l| l.label == label);
                        let first = matches
                            .next()
                            .ok_or_else(|| format!("{}: no link named {label:?}", page.doc.url))?;
                        if matches.next().is_some() {
                            return Err(format!(
                                "{}: multiple links named {label:?}",
                                page.doc.url
                            ));
                        }
                        first.url.clone()
                    };
                    let next = web::open_web(&url)
                        .map_err(|e| format!("click {label:?} → {url}: {e}"))?;
                    *p.borrow_mut() = next;
                    Value::Page(p)
                }
                (Some(Value::Page(p)), "fill") => {
                    let [(k, field), (v, value)] = args.as_slice() else {
                        return Err("fill takes a field name and a value".into());
                    };
                    if !k.is_empty() || !v.is_empty() {
                        return Err("fill takes positional arguments".into());
                    }
                    p.borrow_mut().fill(field, value)?;
                    Value::Page(p)
                }
                (Some(Value::Page(p)), "submit") => {
                    let next = p.borrow().submit(one()?)?;
                    *p.borrow_mut() = next;
                    Value::Page(p)
                }
                (Some(Value::Page(p)), "url") => {
                    none()?;
                    Value::Text(p.borrow().doc.url.clone())
                }
                (Some(Value::Page(p)), "status") => {
                    none()?;
                    Value::Text(p.borrow().doc.status.map(|s| s.to_string()).unwrap_or_default())
                }
                (Some(Value::Page(p)), "requests") => {
                    none()?;
                    Value::Text(p.borrow().doc.requests.clone())
                }
                (Some(Value::Page(p)), "text") => {
                    none()?;
                    Value::Text(p.borrow().text.clone())
                }
                (Some(Value::Page(p)), "should_see") => {
                    let wanted = web::normalize(one()?);
                    let page = p.borrow();
                    if wanted.is_empty() || !web::normalize(&page.text).contains(&wanted) {
                        return Err(format!(
                            "{}: expected visible text {wanted:?}",
                            page.doc.url
                        ));
                    }
                    Value::Bool(true)
                }
                (None, "launch") => Value::Window(self.launch(one()?)?),
                (None, "read_text") => Value::Text(bounded_file(one()?, 1 << 20)?),
                (None, "window") => {
                    let mut app = "";
                    let mut title = "";
                    let mut ms = 5000;
                    for (k, v) in &args {
                        match k.as_str() {
                            "" | "app" => app = v,
                            "title" => title = v,
                            "timeout" => ms = duration(v)?,
                            _ => return Err("unknown window argument".into()),
                        }
                    }
                    Value::Window(self.window(
                        app,
                        title,
                        Instant::after(Duration::from_millis(ms)),
                        true,
                    )?)
                }
                (Some(Value::Window(pid)), "window") => {
                    none()?;
                    Value::Window(pid)
                }
                (Some(Value::Window(pid)), "item") => Value::Item(pid, one()?.into()),
                (Some(Value::Item(pid, item)), "open") => {
                    none()?;
                    self.send(pid, "wait_item", &item, deadline())?;
                    Value::Text(self.send(pid, "call", &format!("open\t{item}"), deadline())?)
                }
                (Some(Value::Window(pid)), "inspect" | "title") => {
                    none()?;
                    Value::Text(self.send(
                        pid,
                        if name == "title" { "window" } else { "inspect" },
                        "",
                        deadline(),
                    )?)
                }
                (Some(Value::Window(pid)), "close") => {
                    none()?;
                    Value::Text(self.send(pid, "close", "", deadline())?)
                }
                (Some(Value::Window(pid)), "click_at") => {
                    let [(kx, x), (ky, y)] = args.as_slice() else {
                        return Err("click_at takes x and y".into());
                    };
                    if !kx.is_empty() || !ky.is_empty() {
                        return Err("expected x and y".into());
                    }
                    Value::Text(self.send(pid, "click_at", &format!("{x},{y}"), deadline())?)
                }
                (
                    Some(Value::Window(pid)),
                    "press" | "type" | "wait" | "click" | "read" | "state",
                ) => Value::Text(self.send(pid, &name, one()?, deadline())?),
                (Some(Value::Window(pid)), _) => {
                    let arg = if args.is_empty() { "" } else { one()? };
                    Value::Text(self.send(pid, "call", &format!("{name}\t{arg}"), deadline())?)
                }
                (Some(Value::Text(t)), "ends_with") => Value::Bool(t.ends_with(one()?)),
                _ => return Err(format!("unknown target or function {name}")),
            })
        }
        let mut v = v.ok_or("unknown variable")?;
        if let Some(atom) = l.equals {
            let expected = self.scalar(atom)?;
            v = Value::Bool(matches!(&v,Value::Text(t) if t==&expected))
        }
        if l.expect && !matches!(v, Value::Bool(true)) {
            return Err("expectation failed".into());
        }
        if let Some(k) = l.bind {
            self.vars.insert(k, v);
            return Ok(None);
        }
        Ok(match v {
            Value::Text(t) if !t.is_empty() => Some(t),
            _ => None,
        })
    }
}
fn duration(s: &str) -> R<u64> {
    let (n, m) = if let Some(n) = s.strip_suffix("ms") {
        (n, 1)
    } else if let Some(n) = s.strip_suffix('s') {
        (n, 1000)
    } else {
        return Err("expected ms or s".into());
    };
    n.parse::<u64>()
        .ok()
        .and_then(|v| v.checked_mul(m))
        .ok_or("invalid duration".into())
}
fn run(io: &mut Io, args: &[&str]) -> R<()> {
    if args == ["apps"] {
        for root in ["/Applications", "/data/Applications"] {
            if let Ok(dir) = fs::read_dir(root) {
                for ent in dir.flatten() {
                    let path = format!("{root}/{}", ent.name);
                    if let Ok(b) = Bundle::load(&path) {
                        let _ = writeln!(
                            io.out,
                            "{}\t{}\t{}",
                            b.name,
                            if b.open_functions { "open" } else { "closed" },
                            path
                        );
                    }
                }
            }
        }
        return Ok(());
    }
    let authority = process::take_startup_handle_of_type(obj::RESOURCE);
    let mut e = Engine {
        authority,
        vars: BTreeMap::new(),
    };
    match args {
        ["windows"] => {
            for (pid, title) in e.windows("", deadline())? {
                let _ = writeln!(io.out, "{pid}\t{title}");
            }
        }
        ["inspect", app] => {
            let pid = e.window(app, "", deadline(), false)?;
            let _ = writeln!(io.out, "{}", e.send(pid, "inspect", "", deadline())?);
        }
        ["call", app, name, rest @ ..] if rest.len() <= 1 => {
            let pid = e.window(app, "", deadline(), false)?;
            let arg = rest.first().copied().unwrap_or("");
            let _ = writeln!(
                io.out,
                "{}",
                e.send(pid, "call", &format!("{name}\t{arg}"), deadline())?
            );
        }
        [path] => {
            let source = bounded_file(path, 256 * 1024)?;
            let mut lines = Vec::new();
            for (i, s) in source.lines().enumerate() {
                if let Some(l) = lang::parse(s).map_err(|m| format!("{path}:{}: {m}", i + 1))? {
                    lines.push((i + 1, l))
                }
            }
            for (i, l) in lines {
                if let Some(s) = e.line(l).map_err(|m| format!("{path}:{i}: {m}"))? {
                    let _ = writeln!(io.out, "{s}");
                }
            }
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}
fn main() -> i32 {
    let mut io = Io::take();
    let args: Vec<_> = process::args().skip(1).collect();
    if args.is_empty() || args == ["--help"] {
        let _ = io.out.write_str(HELP);
        return 0;
    }
    match run(&mut io, &args) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(io.err(), "ys: {e}");
            1
        }
    }
}
