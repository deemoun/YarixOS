//! APK analysis workspace. Browsers show immediate children of the current path.
use super::*;
use alloc::{collections::BTreeMap, sync::Arc};
use yarixos_ui::{ListModel, PanelStyle, Row, Tone};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Findings,
    Manifest,
    Archive,
    Smali,
}
const PAGES: [(Page, &str, Icon); 4] = [
    (Page::Findings, "Findings", Icon::Search),
    (Page::Manifest, "Manifest", Icon::FileText),
    (Page::Archive, "APK contents", Icon::Folder),
    (Page::Smali, "Smali explorer", Icon::Terminal),
];

#[derive(Clone)]
enum Msg {
    Page(usize),
    Browse,
    Pack,
    PackWorkspace(Option<String>),
    PackMode(Option<usize>),
    PackTo(Option<String>),
    PackKey(Option<String>),
    SignCustom,
    CancelKey,
    Chosen(Option<String>),
    Dialog(DialogMsg),
    Export,
    Unpack,
    OpenWorkspace,
    WorkspaceOpened(yarixos_rt::Result<()>),
    UnpackTo(Option<String>),
    Destination(Option<String>),
    Swap,
    Up,
    Find,
    SearchSmali,
    SearchHit(usize),
    FindChanged,
    FindStep(bool),
    CloseFind,
    Finished,
    PreviewMode(usize),
    Wrap(bool),
    Enter(usize),
    Finding(usize),
    Evidence(usize),
}
impl From<DialogMsg> for Msg {
    fn from(m: DialogMsg) -> Self {
        Self::Dialog(m)
    }
}

struct Item {
    label: String,
    icon: Icon,
    key: String,
}
#[derive(Default)]
struct Items(Arc<Vec<Item>>);
impl ListModel for Items {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn row<'a>(&'a self, i: usize, r: &mut Row<'a>) {
        let item = &self.0[i];
        r.icon(item.icon, Tone::Dim).cell(&item.label);
    }
}
#[derive(Default)]
struct Widgets {
    title: WidgetId,
    sidebar: WidgetId,
    nav: WidgetId,
    browser: WidgetId,
    dir: WidgetId,
    up: WidgetId,
    entries: WidgetId,
    heading: WidgetId,
    report: WidgetId,
    document: WidgetId,
    searchbar: WidgetId,
    smali_query: WidgetId,
    hits: WidgetId,
    findbar: WidgetId,
    query: WidgetId,
    count: WidgetId,
    preview_mode: WidgetId,
    wrap: WidgetId,
    export: WidgetId,
    unpack: WidgetId,
    open_workspace: WidgetId,
    swap: WidgetId,
    status: WidgetId,
}
struct Viewer {
    smali: DirectoryIndex,
    archive: DirectoryIndex,
    rule_file: String,
    page: Page,
    folder: String,
    selected: Option<String>,
    preview_data: Option<ArchivePreview>,
    hex_mode: bool,
    workspace: Option<String>,
    pack_mode: usize,
    pack_output: String,
    pack_key: String,
    credentials: [WidgetId; 3],
    hits: Vec<(String, usize)>,
    matches: Vec<core::ops::Range<usize>>,
    inputs: Vec<Arc<Input>>,
    ctx: Context<Msg>,
    worker: Option<yarixos_rt::thread::JoinHandle<Result<Outcome, String>>>,
    w: Widgets,
    dialogs: Dialogs<Msg>,
}
impl Viewer {
    fn start(
        &mut self,
        ui: &mut Ui<Msg>,
        status: &str,
        work: impl FnOnce() -> Result<Outcome, String> + Send + 'static,
    ) {
        if self.worker.is_some() {
            ui.set_text(self.w.status, "An operation is already in progress");
            return;
        }
        let result = yarixos_rt::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(work)
            .and_then(|worker| {
                self.ctx
                    .watch_once(&worker, yarixos_rt::abi::signals::TERMINATED, |_| {
                        Msg::Finished
                    })?;
                self.worker = Some(worker);
                Ok(())
            });
        match result {
            Ok(()) => ui.set_text(self.w.status, status),
            Err(e) => ui.set_text(self.w.status, &format!("Cannot start operation: {e:?}")),
        }
    }
    fn open(&mut self, ui: &mut Ui<Msg>, paths: Vec<String>) {
        let rules = self.rule_file.clone();
        self.start(ui, "Analyzing APK…", move || {
            let inputs = paths
                .iter()
                .map(|p| Input::open(p, &rules).map(Arc::new))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(loaded(inputs))
        });
    }
    fn show(&mut self, ui: &mut Ui<Msg>, data: Vec<Arc<Input>>, comparison: Vec<String>) {
        self.inputs = data;
        self.workspace = None;
        ui.set_list_model(self.w.report, comparison);
        self.page = Page::Findings;
        self.folder.clear();
        self.selected = None;
        let title = self
            .inputs
            .iter()
            .map(|a| a.path.rsplit('/').next().unwrap_or(&a.path))
            .collect::<Vec<_>>()
            .join("  /  ");
        ui.set_text(
            self.w.title,
            if title.is_empty() {
                "APK Inspector"
            } else {
                &title
            },
        );
        self.render(ui);
    }
    fn render(&mut self, ui: &mut Ui<Msg>) {
        let w = &self.w;
        let single = self.inputs.len() == 1;
        let browser = single && matches!(self.page, Page::Smali | Page::Archive);
        self.hits.clear();
        ui.set_visible(w.hits, false);
        ui.set_visible(w.searchbar, single && self.page == Page::Smali);
        ui.set_visible(w.sidebar, single);
        ui.set_visible(w.browser, browser);
        self.preview_data = None;
        ui.set_visible(w.preview_mode, false);
        ui.set_visible(w.wrap, false);
        ui.set_visible(w.findbar, false);
        self.matches.clear();
        ui.set_highlights(w.document, &[], None);
        ui.set_visible(w.document, false);
        ui.set_visible(w.entries, browser);
        ui.set_visible(w.report, !browser && !self.inputs.is_empty());
        ui.set_visible(
            w.open_workspace,
            self.workspace.is_some() && self.page == Page::Archive,
        );
        ui.set_visible(w.unpack, single && self.page == Page::Archive);
        ui.set_visible(w.export, single && self.page == Page::Smali);
        ui.set_visible(w.swap, self.inputs.len() == 2);
        ui.set_text(w.status, "");
        if !single {
            ui.set_text(
                w.heading,
                if self.inputs.is_empty() {
                    "Open an APK or drop one from Files"
                } else {
                    "APK comparison"
                },
            );
            return;
        }
        let idx = PAGES.iter().position(|p| p.0 == self.page).unwrap();
        ui.set_selected(w.nav, Some(idx));
        ui.set_text(w.heading, PAGES[idx].1);
        let a = &self.inputs[0];
        let p = &a.package;
        match self.page {
            Page::Findings => {
                let mut lines = Vec::new();
                for f in &p.findings {
                    let get = |k| f.get(k).and_then(|v| v.as_str()).unwrap_or("");
                    lines.push(format!("{}    {}", get("id"), get("description")));
                }
                if lines.is_empty() {
                    lines.push("No rules matched this APK".into());
                }
                ui.set_list_model(w.report, lines);
                ui.set_text(
                    w.status,
                    &format!(
                        "Rule matches: {}    Scan notes: {}",
                        p.findings.len(),
                        p.scan_notes.len()
                    ),
                );
            }
            Page::Manifest => {
                let lines = p
                    .manifest
                    .iter()
                    .map(|(name, value)| format!("{name}    {value}"))
                    .collect::<Vec<_>>();
                ui.set_list_model(w.report, lines);
                ui.set_text(w.status, &p.manifest["package"]);
            }
            Page::Archive | Page::Smali => self.directory(ui),
        }
    }
    fn directory(&mut self, ui: &mut Ui<Msg>) {
        let index = if self.page == Page::Smali {
            &self.smali
        } else {
            &self.archive
        };
        let items = Items(index.get(&self.folder).cloned().unwrap_or_default());
        let count = items
            .len()
            .saturating_sub(usize::from(!self.folder.is_empty()));
        let selected = items
            .0
            .iter()
            .position(|item| Some(&item.key) == self.selected.as_ref());

        ui.set_list_model(self.w.entries, items);
        ui.set_selected(self.w.entries, selected);
        ui.set_enabled(self.w.up, !self.folder.is_empty());
        ui.set_text(
            self.w.dir,
            if self.folder.is_empty() {
                "/"
            } else {
                self.folder.trim_end_matches('/')
            },
        );
        ui.set_text(self.w.document, "");
        let status = if self.page == Page::Smali && self.inputs[0].package.smali.is_truncated() {
            format!("{count} items    Partial listing (12 MiB preview limit)")
        } else {
            format!("{count} items")
        };
        ui.set_text(self.w.status, &status);
    }
    fn preview(&mut self, ui: &mut Ui<Msg>, row: usize, target: Option<usize>) {
        let Some(item) = ui
            .list_model::<Items>(self.w.entries)
            .and_then(|m| m.0.get(row))
        else {
            return;
        };
        if item.icon == Icon::Folder {
            return;
        }
        let key = item.key.clone();
        let p = &self.inputs[0].package;
        if self.page == Page::Smali {
            let Some(range) = p.smali.classes.get(&key) else {
                return;
            };
            self.configure_wrap(ui, true);
            let lines = &p.smali.lines[range.clone()];
            ui.set_text(self.w.document, &lines.join("\n"));
            let local = target
                .and_then(|n| n.checked_sub(range.start))
                .filter(|&n| n < lines.len());
            let selection = if let Some(n) = local {
                let start = lines[..n].iter().map(|s| s.len() + 1).sum::<usize>();
                start..start + lines[n].len()
            } else {
                0..0
            };
            ui.select_text(self.w.document, selection);
            ui.set_text(self.w.heading, &class_path(&key).unwrap_or(key.clone()));
            ui.set_text(self.w.status, &format!("{} lines", lines.len()));
        } else {
            if self.worker.is_some() {
                ui.set_text(self.w.status, "An operation is already in progress");
                return;
            }
            let input = self.inputs[0].clone();
            let name = key.clone();
            self.start(ui, "Reading archive entry…", move || {
                let preview = input
                    .package
                    .entry_prefix(&name, 64 * 1024, |at, buf| read_at(&input.file, at, buf))
                    .map(|(bytes, size)| format_preview(&bytes, size));
                Ok(Outcome::Preview(name, preview))
            });
            if self.worker.is_none() {
                return;
            }
            ui.set_text(self.w.heading, &key);
            ui.set_text(self.w.document, "");
        }
        ui.set_visible(self.w.document, true);
        ui.set_visible(self.w.entries, false);
        ui.set_enabled(self.w.up, true);
        ui.focus(self.w.document);
        self.selected = Some(key);
    }
    fn configure_wrap(&self, ui: &mut Ui<Msg>, text_view: bool) {
        ui.set_visible(self.w.wrap, text_view);
        let mut options = ui.text_options(self.w.document);
        options.wrap = text_view && ui.checked(self.w.wrap);
        ui.set_text_options(self.w.document, options);
    }
    fn display_preview(&mut self, ui: &mut Ui<Msg>) {
        if let Some(preview) = &self.preview_data {
            self.configure_wrap(ui, !self.hex_mode);
            let (body, status) = if self.hex_mode {
                &preview.hex
            } else {
                &preview.text
            };
            ui.set_text(self.w.document, body);
            ui.set_text(self.w.status, status);
            ui.select_text(self.w.document, 0..0);
            if ui.is_visible(self.w.findbar) {
                self.search(ui);
            }
        }
    }
    fn search(&mut self, ui: &mut Ui<Msg>) {
        let query = ui.text(self.w.query);
        self.matches = yarixos_ui::find::find_all(
            ui.text(self.w.document),
            query,
            false,
            yarixos_ui::find::MAX_MATCHES,
        );
        let current =
            yarixos_ui::find::nearest(&self.matches, ui.text_selection(self.w.document).start);
        self.show_match(ui, current);
    }
    fn show_match(&self, ui: &mut Ui<Msg>, current: Option<usize>) {
        ui.set_highlights(self.w.document, &self.matches, current);
        if let Some(i) = current {
            ui.select_text(self.w.document, self.matches[i].clone());
            let cap = if self.matches.len() == yarixos_ui::find::MAX_MATCHES {
                "+"
            } else {
                ""
            };
            ui.set_text(
                self.w.count,
                &format!("{} of {}{cap}", i + 1, self.matches.len()),
            );
        } else {
            let label = if ui.text(self.w.query).is_empty() {
                ""
            } else {
                "No matches"
            };
            ui.set_text(self.w.count, label);
        }
    }
    fn goto_finding(&mut self, ui: &mut Ui<Msg>, row: usize) {
        if self.page != Page::Findings || self.inputs.len() != 1 {
            return;
        }
        let p = &self.inputs[0].package;
        let Some(f) = p.findings.get(row) else { return };
        let field = |k| f.get(k).and_then(|v| v.as_str()).unwrap_or("");
        let source = field("source");
        if source == "AndroidManifest.xml" {
            let index = p.manifest.keys().position(|k| k == field("attribute"));
            self.page = Page::Manifest;
            self.render(ui);
            ui.set_selected(self.w.report, index);
            ui.focus(self.w.report);
            return;
        }
        if let Some(line) = f.get("listingLine").and_then(|v| v.as_u64())
            .and_then(|n| n.checked_sub(1)).map(|n| n as usize)
            && let Some((key, _)) = p.smali.classes.iter().find(|(_, r)| r.contains(&line))
            && let Some(path) = class_path(key)
        {
            self.selected = Some(key.clone());
            self.folder = parent_folder(&path);
            self.page = Page::Smali;
            self.render(ui);
            if let Some(row) = ui.selected(self.w.entries) {
                self.preview(ui, row, Some(line));
            }
            return;
        }
        let source = source.to_string();
        let evidence = field("evidence").to_string();
        let caller = f.get("caller").and_then(|v| v.as_str()).map(String::from);
        let offset = f.get("codeUnitOffset").and_then(|v| v.as_u64()).map(|v| v as usize);
        let input = self.inputs[0].clone();
        self.start(ui, "Locating call in DEX…", move || {
            let (dex, size) = input.package.entry_prefix(&source, 32 << 20, |at, buf| read_at(&input.file, at, buf))?;
            if size != dex.len() as u64 { return Err("DEX exceeds scan limit".into()); }
            let site = yarix_apk::find_call_site(&source, &dex, &evidence, caller.as_deref(), offset)?;
            Ok(Outcome::CallSite(row, source, site))
        });
    }
}
fn class_path(key: &str) -> Option<String> {
    let (dex, class) = key.split_once(' ')?;
    Some(format!(
        "{dex}/{}.smali",
        class.strip_prefix('L')?.strip_suffix(';')?
    ))
}
fn parent_folder(path: &str) -> String {
    path.trim_end_matches('/')
        .rfind('/')
        .map(|i| path[..=i].into())
        .unwrap_or_default()
}

impl App for Viewer {
    type Msg = Msg;
    fn file_dropped(&mut self, ui: &mut Ui<Msg>, path: String) {
        self.update(ui, Msg::Chosen(Some(path)));
    }
    fn update(&mut self, ui: &mut Ui<Msg>, msg: Msg) {
        match msg {
            Msg::Page(i) if i < PAGES.len() && self.page != PAGES[i].0 => {
                self.page = PAGES[i].0;
                self.folder.clear();
                self.selected = None;
                self.render(ui);
            }
            Msg::SearchSmali if self.page == Page::Smali && self.inputs.len() == 1 => {
                let query = ui.text(self.w.smali_query).trim().to_ascii_lowercase();
                if query.is_empty() {
                    self.render(ui);
                    ui.focus(self.w.smali_query);
                    return;
                }
                let input = self.inputs[0].clone();
                self.start(ui, "Searching Smali…", move || {
                    let smali = &input.package.smali;
                    let mut hits = Vec::new();
                    let mut labels = Vec::new();
                    for (key, range) in &smali.classes {
                        for line in range.clone() {
                            let body = &smali.lines[line];
                            if body.to_ascii_lowercase().contains(&query) {
                                if hits.len() == 500 {
                                    return Ok(Outcome::Search(query, hits, labels, true));
                                }
                                hits.push((key.clone(), line));
                                labels.push(format!("{}:{}  {}", key, line - range.start + 1,
                                    body.trim().chars().take(180).collect::<String>()));
                            }
                        }
                    }
                    Ok(Outcome::Search(query, hits, labels, false))
                });
            }
            Msg::SearchHit(i) => {
                if let Some((key, line)) = self.hits.get(i).cloned()
                    && let Some(path) = class_path(&key)
                {
                    self.folder = parent_folder(&path);
                    self.selected = Some(key);
                    self.render(ui);
                    if let Some(row) = ui.selected(self.w.entries) {
                        self.preview(ui, row, Some(line));
                    }
                }
            }
            Msg::Find if ui.is_visible(self.w.document) => {
                ui.set_visible(self.w.findbar, true);
                ui.focus(self.w.query);
                ui.select_text(self.w.query, 0..ui.text(self.w.query).len());
                self.search(ui);
            }
            Msg::FindChanged if ui.is_visible(self.w.findbar) => self.search(ui),
            Msg::FindStep(forward) if ui.is_visible(self.w.document) => {
                if !ui.is_visible(self.w.findbar) {
                    self.update(ui, Msg::Find);
                } else if let Some((i, _)) =
                    yarixos_ui::find::step(&self.matches, ui.text_selection(self.w.document), forward)
                {
                    self.show_match(ui, Some(i));
                }
            }
            Msg::CloseFind if ui.is_visible(self.w.findbar) => {
                ui.set_visible(self.w.findbar, false);
                ui.set_highlights(self.w.document, &[], None);
                ui.focus(self.w.document);
            }
            Msg::Wrap(enabled) => {
                let mut options = ui.text_options(self.w.document);
                options.wrap = enabled;
                ui.set_text_options(self.w.document, options);
            }
            Msg::PreviewMode(i) => {
                self.hex_mode = i == 1;
                self.display_preview(ui);
            }
            Msg::Finished => {
                if let Some(worker) = self.worker.take() {
                    match worker
                        .join()
                        .map_err(|e| format!("Worker failed: {e:?}"))
                        .and_then(|r| r)
                    {
                        Ok(Outcome::Loaded(inputs, comparison, smali, archive)) => {
                            self.smali = smali;
                            self.archive = archive;
                            self.show(ui, inputs, comparison)
                        }
                        Ok(Outcome::Search(query, hits, labels, capped)) => {
                            if self.page == Page::Smali {
                                self.render(ui);
                                let partial = if self.inputs[0].package.smali.is_truncated() {
                                    " (partial listing)"
                                } else { "" };
                                let count = hits.len();
                                let suffix = if capped { "+" } else { "" };
                                ui.set_text(self.w.status, &format!("{count}{suffix} matching lines for {query}{partial}"));
                                ui.set_text(self.w.heading, "Smali search results");
                                ui.set_visible(self.w.entries, false);
                                ui.set_visible(self.w.hits, true);
                                ui.set_enabled(self.w.up, true);
                                self.hits = hits;
                                ui.set_list_model(self.w.hits, labels);
                            }
                        }
                        Ok(Outcome::Preview(name, result)) => {
                            if self.page == Page::Archive && self.selected.as_ref() == Some(&name) {
                                match result {
                                    Ok(preview) => {
                                        self.preview_data = Some(preview);
                                        ui.set_visible(self.w.preview_mode, true);
                                        self.display_preview(ui);
                                    }
                                    Err(e) => ui.set_text(self.w.status, &e),
                                }
                            }
                        }
                        Ok(Outcome::CallSite(row, source, site)) => {
                            if self.page == Page::Findings && ui.selected(self.w.report) == Some(row) {
                                if let Some(site) = site {
                                    self.page = Page::Smali;
                                    self.folder.clear();
                                    self.selected = None;
                                    self.render(ui);
                                    ui.set_text(self.w.heading, &format!("{source}    {}", site.caller));
                                    let start = site.lines[..site.line].iter().map(|s| s.len() + 1).sum::<usize>();
                                    ui.set_visible(self.w.entries, false);
                                    ui.set_visible(self.w.document, true);
                                    ui.set_enabled(self.w.up, true);
                                    self.configure_wrap(ui, true);
                                    ui.set_text(self.w.document, &site.lines.join("\n"));
                                    ui.select_text(self.w.document, start..start + site.lines[site.line].len());
                                    ui.focus(self.w.document);
                                    ui.set_text(self.w.status, &format!("Call in {source}"));
                                } else {
                                    ui.set_text(self.w.status, &format!("Method referenced in {source}. No matching invoke instruction found."));
                                }
                            }
                        }
                        Ok(Outcome::Packed(path)) => {
                            ui.set_text(self.w.status, &format!("Packed {path}"))
                        }
                        Ok(Outcome::Unpacked(dir)) => {
                            ui.set_text(self.w.status, &format!("Unpacked to {dir}"));
                            self.workspace = Some(dir);
                            ui.set_visible(self.w.open_workspace, self.page == Page::Archive);
                        }
                        Ok(Outcome::Exported(dir)) => {
                            ui.set_text(self.w.status, &format!("Exported to {dir}"))
                        }
                        Err(e) => ui.set_text(self.w.status, &e),
                    }
                }
            }
            Msg::Enter(i) => {
                if let Some(item) = ui
                    .list_model::<Items>(self.w.entries)
                    .and_then(|m| m.0.get(i))
                    && item.icon == Icon::Folder
                {
                    self.folder = item.key.clone();
                    self.selected = None;
                    self.render(ui);
                } else {
                    self.preview(ui, i, None);
                }
            }
            Msg::Up => {
                if self.selected.is_none() {
                    self.folder = parent_folder(&self.folder);
                }
                self.selected = None;
                self.render(ui);
            }
            Msg::Evidence(i) if self.page == Page::Findings && self.inputs.len() == 1 => {
                if let Some(f) = self.inputs[0].package.findings.get(i) {
                    let field = |k| f.get(k).and_then(|v| v.as_str()).unwrap_or("");
                    ui.set_text(
                        self.w.status,
                        &format!(
                            "{}   {}   {}",
                            field("source"),
                            field("evidence"),
                            field("caller")
                        ),
                    );
                }
            }
            Msg::Finding(i) => self.goto_finding(ui, i),
            Msg::OpenWorkspace => {
                if let Some(dir) = self.workspace.clone()
                    && let Err(e) = self.ctx.background(move || process::Command::new("/bin/files").arg(&dir).spawn().map(drop),
                        |r| Msg::WorkspaceOpened(r.and_then(|result| result)))
                {
                    ui.set_text(self.w.status, &format!("Cannot open Files: {e:?}"));
                }
            }
            Msg::WorkspaceOpened(Err(e)) => ui.set_text(self.w.status, &format!("Cannot open Files: {e:?}")),
            Msg::WorkspaceOpened(Ok(())) => {}
            Msg::Pack => {
                let mut dialog = FileDialog::folder().title("Choose unpacked APK folder");
                if let Some(dir) = &self.workspace {
                    dialog = dialog.dir(dir);
                }
                self.dialogs.file(ui, dialog, Msg::PackWorkspace);
            }
            Msg::PackWorkspace(Some(path)) => {
                if let Err(message) = pack::content_root(&path) {
                    ui.set_text(self.w.status, &message);
                    return;
                }
                self.workspace = Some(path.clone());
                self.dialogs.message(
                    ui,
                    yarixos_app::dialogs::MessageBox::new(
                        "Pack APK",
                        &format!("Build from {path}. Choose signing for the new APK."),
                    )
                    .button("Debug key")
                    .button("Unsigned")
                    .button("My keystore…")
                    .cancel("Cancel"),
                    Msg::PackMode,
                );
            }
            Msg::PackMode(Some(mode @ 0..=2)) => {
                self.pack_mode = mode;
                let dir = self.workspace.as_deref().unwrap_or("");
                let name = yarixos_rt::fs::path::file_name(dir);
                let name = if name == "files" {
                    yarixos_rt::fs::path::parent(dir)
                        .map(yarixos_rt::fs::path::file_name)
                        .unwrap_or(name)
                } else {
                    name
                };
                let output = if name.is_empty() {
                    String::from("rebuilt.apk")
                } else {
                    format!("{name}-rebuilt.apk")
                };
                let mut dialog = FileDialog::save(&output).title("Save rebuilt APK");
                if let Some(parent) = self
                    .workspace
                    .as_deref()
                    .and_then(yarixos_rt::fs::path::parent)
                {
                    dialog = dialog.dir(parent);
                }
                self.dialogs.file(ui, dialog, Msg::PackTo);
            }
            Msg::PackTo(Some(path)) if self.pack_mode == 2 => {
                self.pack_output = path;
                self.dialogs.file(
                    ui,
                    FileDialog::open()
                        .title("Choose signing keystore")
                        .filter("Android keystores", &["jks", "keystore", "p12", "pfx"]),
                    Msg::PackKey,
                );
            }
            Msg::PackKey(Some(path)) => {
                self.pack_key = path;
                let [alias, pass, keypass] = &mut self.credentials;
                ui.open_modal(|b| {
                    b.card().width(390).padding(16).spacing(8).children(|b| {
                        b.heading("Sign APK");
                        b.label("Key alias");
                        b.text_field("").bind(alias);
                        b.label("Keystore password");
                        b.text_field("").password().bind(pass);
                        b.label("Key password");
                        b.text_field("")
                            .password()
                            .placeholder("Leave empty to use keystore password")
                            .on_submit(Msg::SignCustom)
                            .bind(keypass);
                        b.row().spacing(8).children(|b| {
                            b.spacer();
                            b.button("Cancel").cancel_button().on_click(Msg::CancelKey);
                            b.button("Pack and sign")
                                .primary()
                                .default_button()
                                .on_click(Msg::SignCustom);
                        });
                    });
                });
                ui.focus(*alias);
            }
            Msg::CancelKey => {
                ui.close_modal();
            }
            Msg::SignCustom => {
                let [alias, pass, keypass] = self.credentials;
                let alias = ui.text(alias).to_string();
                let pw = zeroize::Zeroizing::new(ui.text(pass).to_string());
                let kp = zeroize::Zeroizing::new(ui.text(keypass).to_string());
                ui.wipe_text(pass);
                ui.wipe_text(keypass);
                ui.close_modal();
                if let Some(dir) = self.workspace.clone() {
                    let dest = self.pack_output.clone();
                    let key = self.pack_key.clone();
                    self.start(ui, "Signing APK…", move || {
                        pack::build(
                            &dir,
                            &dest,
                            pack::Signing::Keystore {
                                path: key,
                                alias,
                                password: pw,
                                keypass: kp,
                            },
                        )?;
                        Ok(Outcome::Packed(dest))
                    });
                }
            }
            Msg::PackTo(Some(path)) => {
                if let Some(dir) = self.workspace.clone() {
                    let sign = if self.pack_mode == 0 {
                        pack::Signing::Debug
                    } else {
                        pack::Signing::Unsigned
                    };
                    self.start(ui, "Packing APK…", move || {
                        pack::build(&dir, &path, sign)?;
                        Ok(Outcome::Packed(path))
                    });
                }
            }
            Msg::Unpack if self.inputs.len() == 1 => self.dialogs.file(
                ui,
                FileDialog::save("workspace").title("Unpack APK to a new folder"),
                Msg::UnpackTo,
            ),
            Msg::UnpackTo(Some(dir)) if self.inputs.len() == 1 => {
                let path = self.inputs[0].path.clone();
                let rules = self.rule_file.clone();
                self.start(ui, "Unpacking APK…", move || {
                    workspace::unpack(&path, &rules, &dir)?;
                    Ok(Outcome::Unpacked(dir))
                });
            }
            Msg::Export if self.inputs.len() == 1 => self.dialogs.file(
                ui,
                FileDialog::save("smali").title("Export classes to a new folder"),
                Msg::Destination,
            ),
            Msg::Destination(Some(dir)) if self.inputs.len() == 1 => {
                let input = self.inputs[0].clone();
                self.start(ui, "Exporting Smali…", move || {
                    export_code(&input.package, &dir)?;
                    Ok(Outcome::Exported(dir))
                });
            }
            Msg::Swap if self.inputs.len() == 2 => {
                let mut inputs = self.inputs.clone();
                inputs.swap(0, 1);
                self.start(ui, "Comparing APKs…", move || Ok(loaded(inputs)));
            }
            Msg::Browse => {
                let dir = self
                    .inputs
                    .first()
                    .and_then(|a| yarixos_rt::fs::path::parent(&a.path))
                    .unwrap_or("/shared");
                self.dialogs.file(
                    ui,
                    FileDialog::open()
                        .dir(dir)
                        .filter("Android packages", &["apk"]),
                    Msg::Chosen,
                );
            }
            Msg::Chosen(Some(p)) => self.open(ui, alloc::vec![p]),
            Msg::Dialog(m) => self.dialogs.update(ui, m),
            _ => {}
        }
    }
}
struct ArchivePreview {
    text: (String, String),
    hex: (String, String),
}
fn format_preview(bytes: &[u8], size: u64) -> ArchivePreview {
    let decoded = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little = bytes[0] == 0xff;
        core::char::decode_utf16(bytes[2..].chunks_exact(2).map(|pair| {
            let word = [pair[0], pair[1]];
            if little {
                u16::from_le_bytes(word)
            } else {
                u16::from_be_bytes(word)
            }
        }))
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
    } else {
        String::from_utf8_lossy(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
            .into_owned()
    };
    let text = decoded
        .chars()
        .map(|c| {
            if c.is_control() && !matches!(c, '\n' | '\r' | '\t') {
                char::REPLACEMENT_CHARACTER
            } else {
                c
            }
        })
        .collect();
    let shown = bytes.len().min(4096);
    let mut out = String::new();
    for (i, row) in bytes[..shown].chunks(16).enumerate() {
        let _ = write!(out, "{:08x}  ", i * 16);
        for b in row {
            let _ = write!(out, "{b:02x} ");
        }
        out.push('\n');
    }
    ArchivePreview {
        text: (text, format!("Text · {} of {size} bytes", bytes.len())),
        hex: (out, format!("Hex · {shown} of {size} bytes")),
    }
}
enum Outcome {
    Search(String, Vec<(String, usize)>, Vec<String>, bool),
    CallSite(usize, String, Option<yarix_apk::CallSite>),
    Packed(String),
    Loaded(Vec<Arc<Input>>, Vec<String>, DirectoryIndex, DirectoryIndex),
    Exported(String),
    Unpacked(String),
    Preview(String, Result<ArchivePreview, String>),
}
type DirectoryIndex = BTreeMap<String, Arc<Vec<Item>>>;

fn index_paths<'a>(paths: impl Iterator<Item = (String, &'a String)>) -> DirectoryIndex {
    let mut dirs = BTreeMap::<String, BTreeMap<(bool, String), Item>>::new();
    for (path, key) in paths {
        let mut prefix = String::new();
        for component in path.split_inclusive('/') {
            let folder = component.ends_with('/');
            let label = component.trim_end_matches('/');
            if label.is_empty() {
                break;
            }

            let next = if folder {
                format!("{prefix}{component}")
            } else {
                key.clone()
            };
            dirs.entry(prefix)
                .or_default()
                .entry((!folder, label.into()))
                .or_insert_with(|| Item {
                    label: label.into(),
                    icon: if folder { Icon::Folder } else { Icon::FileText },
                    key: next.clone(),
                });
            prefix = next;
            if folder {
                dirs.entry(prefix.clone()).or_default();
            }
        }
    }
    dirs.into_iter()
        .map(|(dir, children)| {
            let mut rows = Vec::new();
            if !dir.is_empty() {
                rows.push(Item {
                    label: "..".into(),
                    icon: Icon::Folder,
                    key: parent_folder(&dir),
                });
            }
            rows.extend(children.into_values());
            (dir, Arc::new(rows))
        })
        .collect()
}
fn loaded(inputs: Vec<Arc<Input>>) -> Outcome {
    let lines = match inputs.as_slice() {
        [a, b] => yarix_apk::diff_report(&a.path, &a.package, &b.path, &b.package).lines,
        _ => Vec::new(),
    };
    let (smali, archive) = if let [a] = inputs.as_slice() {
        (
            index_paths(
                a.package
                    .smali
                    .classes
                    .keys()
                    .filter_map(|key| Some((class_path(key)?, key))),
            ),
            index_paths(a.package.entries.keys().map(|key| (key.clone(), key))),
        )
    } else {
        Default::default()
    };
    Outcome::Loaded(inputs, lines, smali, archive)
}
pub(super) fn viewer(paths: Vec<String>, rule_file: String) -> i32 {
    yarixos_app::run(
        WindowOptions::new("APK Inspector", 980, 610)
            .min_size(580, 380)
            .app("APK Inspector", Icon::Search),
        move |ui: &mut Ui<Msg>, ctx: &Context<Msg>| {
            let mut w = Widgets::default();
            ui.on_key(|key, mods, _| match key {
                yarixos_ui::Key::Char('f') if mods.ctrl && !mods.alt => Some(Msg::Find),
                yarixos_ui::Key::F(3) => Some(Msg::FindStep(!mods.shift)),
                yarixos_ui::Key::Escape => Some(Msg::CloseFind),
                _ => None,
            });
            ui.build(|b| {
                b.column().fill().children(|b| {
                    b.row()
                        .style(PanelStyle::Toolbar)
                        .padding(8)
                        .spacing(12)
                        .children(|b| {
                            b.heading("").fill().bind(&mut w.title);
                            b.button("Open APK…").on_click(Msg::Browse);
                            b.button("Pack APK…").on_click(Msg::Pack);
                        });
                    b.row()
                        .fill()
                        .align_items(yarixos_ui::Align::Stretch)
                        .children(|b| {
                            b.column()
                                .width(225)
                                .style(PanelStyle::Sidebar)
                                .padding(8)
                                .spacing(6)
                                .bind(&mut w.sidebar)
                                .children(|b| {
                                    b.list(Items(
                                        PAGES
                                            .iter()
                                            .map(|(_, label, icon)| Item {
                                                label: (*label).into(),
                                                icon: *icon,
                                                key: String::new(),
                                            })
                                            .collect::<Vec<_>>()
                                            .into(),
                                    ))
                                    .transparent()
                                    .height(126)
                                    .on_select(Msg::Page)
                                    .bind(&mut w.nav);
                                });
                            b.column().fill().padding(10).spacing(8).children(|b| {
                                b.row().spacing(6).children(|b| {
                                    b.label("").fill().bind(&mut w.heading);
                                    b.segmented(&["Text", "Hex"], 0)
                                        .on_select(Msg::PreviewMode)
                                        .bind(&mut w.preview_mode);
                                    b.checkbox("Wrap lines", true)
                                        .on_toggle(Msg::Wrap)
                                        .bind(&mut w.wrap);
                                    b.button("Open workspace in Files")
                                        .on_click(Msg::OpenWorkspace)
                                        .bind(&mut w.open_workspace);
                                    b.button("Unpack APK…")
                                        .on_click(Msg::Unpack)
                                        .bind(&mut w.unpack);
                                    b.button("Export Smali…")
                                        .on_click(Msg::Export)
                                        .bind(&mut w.export);
                                    b.button("Swap builds")
                                        .on_click(Msg::Swap)
                                        .bind(&mut w.swap);
                                });
                                b.column().spacing(6).bind(&mut w.browser).children(|b| {
                                    b.row().spacing(4).children(|b| {
                                        b.icon_button(Icon::ArrowUp)
                                            .flat()
                                            .tooltip("Parent folder")
                                            .on_click(Msg::Up)
                                            .bind(&mut w.up);
                                        b.label("").dim().fill().bind(&mut w.dir);
                                    });
                                });
                                b.row().spacing(6).bind(&mut w.searchbar).children(|b| {
                                    b.text_field("").placeholder("Search all listed Smali classes")
                                        .fill().on_submit(Msg::SearchSmali).bind(&mut w.smali_query);
                                    b.button("Search").on_click(Msg::SearchSmali);
                                });
                                b.list(Vec::<String>::new()).fill()
                                    .on_activate(Msg::SearchHit).bind(&mut w.hits);
                                b.list(Items::default())
                                    .fill()
                                    .on_activate(Msg::Enter)
                                    .bind(&mut w.entries);
                                b.list(Vec::<String>::new())
                                    .fill()
                                    .on_select(Msg::Evidence)
                                    .on_activate(Msg::Finding)
                                    .bind(&mut w.report);
                                b.row().spacing(6).bind(&mut w.findbar).children(|b| {
                                    b.text_field("")
                                        .placeholder("Find in preview")
                                        .fill()
                                        .on_change(Msg::FindChanged)
                                        .on_submit(Msg::FindStep(true))
                                        .bind(&mut w.query);
                                    b.label("").small().bind(&mut w.count);
                                    b.icon_button(Icon::ChevronUp)
                                        .tooltip("Previous match (Shift+F3)")
                                        .on_click(Msg::FindStep(false));
                                    b.icon_button(Icon::ChevronDown)
                                        .tooltip("Next match (Enter or F3)")
                                        .on_click(Msg::FindStep(true));
                                    b.icon_button(Icon::Close)
                                        .tooltip("Close find (Esc)")
                                        .on_click(Msg::CloseFind);
                                });
                                b.text_area("")
                                    .mono()
                                    .wrap(false)
                                    .line_numbers(true)
                                    .read_only(true)
                                    .plain()
                                    .placeholder("Select a file from the folder browser")
                                    .fill()
                                    .bind(&mut w.document);
                            });
                        });
                    b.row()
                        .style(PanelStyle::StatusBar)
                        .padding(4)
                        .children(|b| {
                            b.label("").small().dim().fill().bind(&mut w.status);
                        });
                });
            });
            let mut v = Viewer {
                ctx: ctx.clone(),
                worker: None,
                smali: Default::default(),
                archive: Default::default(),
                rule_file,
                page: Page::Findings,
                folder: String::new(),
                selected: None,
                preview_data: None,
                hex_mode: false,
                workspace: None,
                pack_mode: 0,
                pack_output: String::new(),
                pack_key: String::new(),
                credentials: [WidgetId::NONE; 3],
                hits: Vec::new(),
                matches: Vec::new(),
                inputs: Vec::new(),
                w,
                dialogs: Dialogs::new(),
            };
            v.show(ui, Vec::new(), Vec::new());
            if !paths.is_empty() {
                v.open(ui, paths);
            }
            v
        },
    )
}
