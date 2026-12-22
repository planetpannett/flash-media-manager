//! The main window: libraries on the left, titles on the right.

use crate::posters::Posters;
use crate::settings::{Mode, Settings, View};
use crate::theme::{self, bold, Pal};
use crate::update::{self, Release};
use crate::{platform, widgets};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui};
use crate::settings_view::anime_library;
use fmm_core::api::{self, Linker, Server, Servers, Service};
use fmm_core::model::{channel_rank, norm, own_folders, Data, Item, Kind, Link, Manager};
use fmm_core::{log, util};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering as Sync};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Never,
    Watched,
    All,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Col {
    Title,
    Library,
    Added,
    Size,
    Video,
    Audio,
    Channels,
    Plays,
    Last,
    Manager,
}

/// Column, heading, share of the width.
const COLS: [(Col, &str, f32); 10] = [
    (Col::Title, "Title", 2.4),
    (Col::Library, "Library", 1.25),
    (Col::Added, "Added", 1.1),
    (Col::Size, "Size", 0.85),
    (Col::Video, "Video", 0.75),
    (Col::Audio, "Audio", 0.75),
    (Col::Channels, "Channels", 0.95),
    (Col::Plays, "Plays", 0.65),
    (Col::Last, "Last watched", 1.25),
    (Col::Manager, "Managed by", 1.1),
];
const TICK: f32 = 40.0;

enum Msg {
    Step(String),
    Loaded(Result<Data, String>),
    Tested(Service, Server, Result<String, String>),
    Release(bool, Result<Option<Release>, String>),
    Installing(Result<(), String>),
    Deleted(String, Result<(), String>),
    Linked(String, Result<Link, String>),
    NotLinked(String),
    DeleteDone,
}

struct Pick {
    key: String,
    title: String,
    kind: Kind,
    watched: bool,
    last: String,
    link: Link,
}

/// The progress window while titles are deleted.
struct Deleting {
    /// Key, title, size, manager, and how it went.
    list: Vec<(String, String, u64, &'static str, Option<Result<(), String>>)>,
    over: bool,
    stop: Arc<AtomicBool>,
}

pub struct App {
    pub settings: Settings,
    pub pal: Pal,
    pub draft: Servers,
    pub tests: HashMap<Service, Result<String, String>>,
    pub testing: HashSet<Service>,
    pub saved: bool,
    pub checking: bool,
    pub update_text: String,
    pub release: Option<Release>,
    pub error: String,
    logo: Option<egui::TextureHandle>,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
    ctx: egui::Context,
    pub data: Data,
    /// Titles being added to Sonarr or Radarr.
    pub linking: HashSet<String>,
    /// How many were linked, and how many couldn't be.
    pub linked: (usize, usize),
    pub link_stop: Arc<AtomicBool>,
    /// The library to link everything in. None is all of them.
    pub link_lib: Option<usize>,
    link_all: bool,
    loaded: bool,
    loading: Option<String>,
    show_settings: bool,
    lib: Option<usize>,
    tab: Tab,
    search: String,
    age: i64,
    sort: Col,
    desc: bool,
    rows: Vec<usize>,
    rows_size: u64,
    dirty: bool,
    selected: HashSet<String>,
    asking: Option<Vec<Pick>>,
    block: bool,
    staying: String,
    deleting: Option<Deleting>,
    /// Values hidden in each column.
    hide: HashMap<Col, HashSet<String>>,
    /// The open column filter, where it is, and whether it has only just opened.
    menu: Option<(Col, egui::Pos2, bool)>,
    /// Never watched, watched, everything.
    counts: [usize; 3],
    /// The connections the list was loaded with.
    used: Servers,
    posters: Posters,
    theme_at: Instant,
    auto_dark: bool,
}

impl App {
    pub fn new(ctx: egui::Context, settings: Settings) -> Self {
        theme::fonts(&ctx);
        let pal = theme::palette(is_dark(settings.mode), settings.accent);
        theme::apply(&ctx, &pal);
        let img = egui::ColorImage::from_rgba_unmultiplied([128, 128], include_bytes!("../assets/icon_128.rgba"));
        let logo = Some(ctx.load_texture("logo", img, egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..Default::default() }));
        let (tx, rx) = mpsc::channel();
        let ready = settings.servers.plex.is_set() && settings.servers.tautulli.is_set();
        let mut a = Self {
            draft: settings.servers.clone(),
            pal,
            tests: HashMap::new(),
            testing: HashSet::new(),
            saved: ready,
            checking: false,
            update_text: String::new(),
            release: None,
            error: String::new(),
            logo,
            tx,
            rx,
            posters: Posters::new(&ctx),
            ctx,
            data: Data::default(),
            linking: HashSet::new(),
            linked: (0, 0),
            link_stop: Default::default(),
            link_lib: None,
            link_all: false,
            loaded: false,
            loading: None,
            show_settings: !ready,
            lib: None,
            tab: Tab::Never,
            search: String::new(),
            age: 0,
            sort: Col::Size,
            desc: true,
            rows: Vec::new(),
            rows_size: 0,
            dirty: true,
            selected: HashSet::new(),
            asking: None,
            block: true,
            staying: String::new(),
            deleting: None,
            hide: HashMap::new(),
            menu: None,
            counts: [0; 3],
            used: Servers::default(),
            theme_at: Instant::now(),
            auto_dark: is_dark(Mode::Auto),
            settings,
        };
        if ready {
            a.refresh();
        }
        if a.settings.check_updates {
            a.check_updates(false);
        }
        a
    }

    /// Run something in the background and send back what it returns.
    fn background(&self, f: impl FnOnce(&dyn Fn(Msg)) + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            f(&|m| {
                let _ = tx.send(m);
                ctx.request_repaint();
            })
        });
    }

    fn refresh(&mut self) {
        if self.loading.is_some() || self.deleting.is_some() || !self.linking.is_empty() {
            return;
        }
        self.error.clear();
        self.selected.clear();
        self.loading = Some("Connecting".into());
        self.menu = None;
        let s = self.settings.servers.clone();
        self.used = s.clone();
        self.background(move |send| {
            let r = api::load(&s, &|t| send(Msg::Step(t)));
            send(Msg::Loaded(r));
        });
    }

    pub fn start_test(&mut self, s: Service, server: Server) {
        self.testing.insert(s);
        self.background(move |send| {
            let r = api::test(s, &server);
            send(Msg::Tested(s, server, r));
        });
    }

    pub fn save_settings(&mut self) {
        if let Err(e) = self.settings.save() {
            self.error = format!("Couldn't save your settings: {e}");
            log::write(&self.error);
        }
    }

    pub fn save_connections(&mut self) {
        if self.deleting.is_some() || self.loading.is_some() || !self.linking.is_empty() {
            self.error = "Wait for the current job to finish, then save again.".into();
            return;
        }
        self.settings.servers = self.draft.clone();
        self.error.clear();
        self.save_settings();
        if self.error.is_empty() {
            self.saved = true;
            self.posters.clear();
            if self.settings.servers.plex.is_set() && self.settings.servers.tautulli.is_set() {
                self.refresh();
            }
        }
    }

    /// A connection that passes its test is saved straight away.
    fn keep(&mut self, s: Service, server: Server) {
        let v = &mut self.settings.servers;
        let old = match s {
            Service::Plex => &mut v.plex,
            Service::Tautulli => &mut v.tautulli,
            Service::Sonarr => &mut v.sonarr,
            Service::Radarr => &mut v.radarr,
        };
        if *old != server {
            *old = server;
            self.save_settings();
        }
        self.saved = self.settings.servers == self.draft;
    }

    pub fn check_updates(&mut self, asked: bool) {
        self.checking = true;
        if asked {
            self.update_text = "Checking…".into();
        }
        self.background(move |send| send(Msg::Release(asked, update::latest())));
    }

    pub fn install_update(&mut self, url: String, name: String, sha256: String) {
        self.checking = true;
        self.update_text = "Downloading the new version…".into();
        self.background(move |send| send(Msg::Installing(update::install(&url, &name, &sha256))));
    }

    fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Step(s) => self.loading = Some(s),
                Msg::Loaded(r) => {
                    self.loading = None;
                    self.asking = None;
                    self.selected.clear();
                    match r {
                        Ok(d) => {
                            self.error = d.notes.join("\n");
                            let name = self.lib.and_then(|l| self.data.libraries.get(l)).map(|l| l.key.clone());
                            self.lib = name.and_then(|k| d.libraries.iter().position(|l| l.key == k));
                            self.data = d;
                            self.link_lib = None;
                            self.loaded = true;
                        }
                        Err(e) => {
                            log::write(&format!("Load failed: {e}"));
                            self.error = e;
                        }
                    }
                    self.dirty = true;
                }
                Msg::Tested(s, server, r) => {
                    self.testing.remove(&s);
                    let now = match s {
                        Service::Plex => &self.draft.plex,
                        Service::Tautulli => &self.draft.tautulli,
                        Service::Sonarr => &self.draft.sonarr,
                        Service::Radarr => &self.draft.radarr,
                    };
                    // Ignore the answer if the details were changed meanwhile.
                    if *now == server {
                        if r.is_ok() {
                            self.keep(s, server);
                        }
                        self.tests.insert(s, r);
                    }
                }
                Msg::Release(asked, r) => {
                    self.checking = false;
                    match r {
                        Ok(Some(r)) if update::newer(&r.version, update::current()) => {
                            self.update_text = format!("Version {} is available. You have {}.", r.version, update::current());
                            self.release = Some(r);
                        }
                        Ok(_) if asked => self.update_text = format!("You have the latest version, {}.", update::current()),
                        Err(e) if asked => self.update_text = format!("Couldn't check: {e}"),
                        _ => {}
                    }
                }
                Msg::Installing(r) => {
                    self.checking = false;
                    self.update_text = match r {
                        Ok(()) => "The installer is opening.".into(),
                        Err(e) => format!("Couldn't update: {e}"),
                    };
                }
                Msg::Deleted(key, r) => {
                    let Some(d) = &mut self.deleting else { continue };
                    let Some(row) = d.list.iter_mut().find(|l| l.0 == key) else { continue };
                    match &r {
                        Ok(()) => {
                            log::write(&format!("Deleted {}", row.1));
                            self.data.items.retain(|i| i.key != key);
                            self.selected.remove(&key);
                            self.dirty = true;
                        }
                        Err(e) => log::write(&format!("Couldn't delete {}: {e}", row.1)),
                    }
                    row.4 = Some(r);
                }
                Msg::NotLinked(key) => drop(self.linking.remove(&key)),
                Msg::Linked(key, r) => {
                    self.linking.remove(&key);
                    let Some(i) = self.data.items.iter_mut().find(|i| i.key == key) else { continue };
                    match r {
                        Ok(l) => {
                            self.linked.0 += 1;
                            i.link = Some(l);
                            i.why.clear();
                            i.can_link = false;
                            self.dirty = true;
                        }
                        Err(e) => {
                            self.linked.1 += 1;
                            log::write(&format!("Couldn't link {}: {e}", i.title));
                            if !self.error.is_empty() {
                                self.error.push('\n');
                            }
                            self.error.push_str(&format!("Couldn't link {}: {e}.", i.title));
                        }
                    }
                }
                Msg::DeleteDone => {
                    if let Some(d) = &mut self.deleting {
                        d.over = true;
                    }
                }
            }
        }
    }

    /// Titles in a library (or all of them) that could be linked.
    pub fn linkable(&self, lib: Option<usize>) -> Vec<&Item> {
        self.data.items.iter().filter(|i| i.can_link && i.link.is_none() && lib.is_none_or(|l| i.lib == l)).collect()
    }

    pub fn ask_link_all(&mut self) {
        self.link_all = self.loading.is_none() && self.deleting.is_none() && self.linking.is_empty();
    }

    /// Check before linking a whole library.
    fn link_warning(&mut self, ctx: &egui::Context) {
        if !self.link_all {
            return;
        }
        let p = self.pal;
        dim(ctx);
        let all = self.linkable(self.link_lib);
        let place = self.link_lib.and_then(|l| self.data.libraries.get(l)).map_or("all libraries".to_string(), |l| l.title.clone());
        let keys: Vec<String> = all.iter().map(|i| i.key.clone()).collect();
        let s = &self.settings;
        let (mut go, mut cancel) = (false, false);
        dialog(ctx, &p, "link_all", |ui| {
            ui.label(RichText::new(format!("Link {} in {place}?", titles(keys.len()))).font(bold(21.0)));
            for (kind, name, list, quality, monitor) in [
                (Kind::Movie, "Radarr", &self.data.radarr_profiles, s.radarr_quality, s.radarr_monitor),
                (Kind::Show, "Sonarr", &self.data.sonarr_profiles, s.sonarr_quality, s.sonarr_monitor),
            ] {
                let n = all.iter().filter(|i| i.kind == kind).count();
                if n > 0 {
                    let quality = api::pick_profile(list, quality).map_or("", |q| &q.1);
                    let monitor = if monitor { "monitored" } else { "not monitored" };
                    ui.label(RichText::new(format!("{} to {name}: {quality}, {monitor}", titles(n))).color(p.soft));
                }
            }
            ui.label(RichText::new("Your files stay where they are. This can take a while for a big library.").color(p.soft));
            ui.add_space(4.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                go = widgets::primary(ui, &p, &format!("Link {}", titles(keys.len()))).clicked();
                cancel = widgets::plain(ui, &p, "Cancel").clicked();
            });
        });
        if go {
            self.start_link(keys);
        }
        if go || cancel || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.link_all = false;
        }
    }

    /// Add titles to Sonarr or Radarr, using the choices in Settings.
    fn start_link(&mut self, keys: Vec<String>) {
        if self.loading.is_some() || self.deleting.is_some() {
            return;
        }
        if self.linking.is_empty() {
            self.error.clear();
            self.linked = (0, 0);
            self.link_stop = Default::default();
        }
        let keys: HashSet<String> = keys.into_iter().collect();
        let anime = anime_library(&self.settings.anime, &self.data.libraries);
        let items = &self.data.items;
        let wanted: Vec<usize> = (0..items.len()).filter(|&n| items[n].can_link && items[n].link.is_none() && keys.contains(&items[n].key)).collect();
        let mut jobs = Vec::new();
        for (&n, folder) in wanted.iter().zip(own_folders(items, &wanted)) {
            let i = &items[n];
            if self.linking.insert(i.key.clone()) {
                jobs.push((i.clone(), folder, self.data.libraries.get(i.lib).is_some_and(|l| l.key == anime)));
            }
        }
        let (s, stop) = (self.settings.clone(), self.link_stop.clone());
        self.background(move |send| {
            for (kind, m, quality, monitor) in
                [(Kind::Movie, Manager::Radarr, s.radarr_quality, s.radarr_monitor), (Kind::Show, Manager::Sonarr, s.sonarr_quality, s.sonarr_monitor)]
            {
                let mut linker = None;
                for (i, folder, anime) in jobs.iter().filter(|j| j.0.kind == kind) {
                    if stop.load(Sync::Relaxed) {
                        send(Msg::NotLinked(i.key.clone()));
                        continue;
                    }
                    let r = folder.clone().and_then(|f| {
                        let l = linker.get_or_insert_with(|| Linker::new(&s.servers, m, quality, monitor));
                        l.as_mut().map_err(|e| e.clone())?.add(i, &f, *anime)
                    });
                    send(Msg::Linked(i.key.clone(), r));
                }
            }
        });
    }

    fn start_delete(&mut self) {
        if self.deleting.is_some() || self.loading.is_some() || !self.linking.is_empty() {
            return;
        }
        let Some(picks) = self.asking.take() else { return };
        let stop = Arc::new(AtomicBool::new(false));
        let mut jobs = Vec::new();
        let mut list = Vec::new();
        for p in picks {
            let Some(lib) = self.data.items.iter().find(|i| i.key == p.key).and_then(|i| self.data.libraries.get(i.lib)) else { continue };
            jobs.push((p.key.clone(), p.link.clone(), lib.key.clone()));
            list.push((p.key, p.title, p.link.size, p.link.manager.name(), None));
        }
        self.deleting = Some(Deleting { list, over: false, stop: stop.clone() });
        let (servers, block) = (self.settings.servers.clone(), self.block);
        self.background(move |send| {
            let mut libs = HashSet::new();
            for (key, link, lib) in jobs {
                if stop.load(Sync::Relaxed) {
                    break;
                }
                let r = api::delete(&servers, &link, block);
                if r.is_ok() {
                    libs.insert(lib);
                }
                send(Msg::Deleted(key, r));
            }
            send(Msg::DeleteDone);
            for l in libs {
                let _ = api::plex_rescan(&servers.plex, &l);
            }
        });
    }

    fn rebuild(&mut self) {
        self.dirty = false;
        let q = norm(&self.search);
        let raw = self.search.trim().to_lowercase();
        let cutoff = util::now() - self.age * 30 * 86400;
        let d = &self.data;
        let mut rows: Vec<usize> = (0..d.items.len())
            .filter(|&n| {
                let i = &d.items[n];
                self.lib.is_none_or(|l| i.lib == l)
                    && match self.tab {
                        Tab::Never => i.plays == 0,
                        Tab::Watched => i.plays > 0,
                        Tab::All => true,
                    }
                    && self.shown(i, None)
                    && (self.age == 0 || i.added <= cutoff)
                    && (raw.is_empty() || i.title.to_lowercase().contains(&raw) || (!q.is_empty() && norm(&i.title).contains(&q)))
            })
            .collect();
        let names: Vec<String> = d.items.iter().map(|i| sort_title(&i.title)).collect();
        let lib = |i: &Item| d.libraries.get(i.lib).map(|l| l.title.to_lowercase()).unwrap_or_default();
        rows.sort_by(|&a, &b| {
            let (x, y) = (&d.items[a], &d.items[b]);
            let o = match self.sort {
                Col::Title => Ordering::Equal,
                Col::Library => lib(x).cmp(&lib(y)),
                Col::Added => x.added.cmp(&y.added),
                Col::Size => x.size.cmp(&y.size),
                Col::Video => x.video.cmp(&y.video),
                Col::Audio => x.audio.cmp(&y.audio),
                Col::Channels => channel_rank(&x.channels).cmp(&channel_rank(&y.channels)),
                Col::Plays => x.plays.cmp(&y.plays),
                Col::Last => x.last.cmp(&y.last),
                Col::Manager => manager(x).cmp(manager(y)),
            };
            let t = names[a].cmp(&names[b]);
            let flip = |o: Ordering| if self.desc { o.reverse() } else { o };
            if self.sort == Col::Title {
                flip(t)
            } else {
                flip(o).then(t)
            }
        });
        self.counts = [0; 3];
        for i in d.items.iter().filter(|i| self.lib.is_none_or(|l| i.lib == l)) {
            self.counts[usize::from(i.plays > 0)] += 1;
            self.counts[2] += 1;
        }
        // Only titles you can see stay ticked.
        if !self.selected.is_empty() {
            let keys: HashSet<&str> = rows.iter().map(|&n| d.items[n].key.as_str()).collect();
            self.selected.retain(|k| keys.contains(k.as_str()));
        }
        self.rows_size = rows.iter().map(|&n| d.items[n].size).sum();
        self.rows = rows;
    }

    /// A title's value in a column that can be filtered.
    fn value(&self, i: &Item, c: Col) -> Option<String> {
        let blank = |s: &str| if s.is_empty() { "Unknown".to_string() } else { s.to_string() };
        let year = |t: i64| if t > 0 { util::civil(t).0.to_string() } else { "Unknown".into() };
        Some(match c {
            Col::Library => self.data.libraries.get(i.lib).map(|l| l.title.clone()).unwrap_or_default(),
            Col::Added => year(i.added),
            Col::Video => blank(&i.video),
            Col::Audio => blank(&i.audio),
            Col::Channels => blank(&i.channels),
            Col::Last if i.plays == 0 => "Never".into(),
            Col::Last => year(i.last),
            Col::Manager => manager(i).into(),
            _ => return None,
        })
    }

    /// Does it get past the column filters, leaving one of them out?
    fn shown(&self, i: &Item, skip: Option<Col>) -> bool {
        self.hide.iter().all(|(c, h)| Some(*c) == skip || h.is_empty() || !self.value(i, *c).is_some_and(|v| h.contains(&v)))
    }

    fn filtered(&self, c: Col) -> bool {
        self.hide.get(&c).is_some_and(|h| !h.is_empty())
    }

    fn changed(&mut self) {
        self.dirty = true;
    }

    pub fn paint_logo(&self, ui: &Ui, r: Rect) {
        if let Some(t) = &self.logo {
            ui.painter().image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let p = self.pal;
        let (top, _) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
        widgets::drag_area(ui, top, "drag_side");
        self.paint_logo(ui, Rect::from_min_size(top.min + vec2(6.0, 10.0), vec2(38.0, 38.0)));
        let x = top.left() + 54.0;
        ui.painter().text(pos2(x, top.top() + 20.0), Align2::LEFT_CENTER, "Flash Media Manager", bold(15.0), p.text);
        ui.painter().text(pos2(x, top.top() + 39.0), Align2::LEFT_CENTER, "Saving Space", FontId::proportional(13.0), p.dim);
        ui.add_space(8.0);

        let foot = if self.release.is_some() { 150.0 } else { 108.0 };
        let h = (ui.available_height() - foot).max(60.0);
        ui.allocate_ui(vec2(ui.available_width(), h), |ui| {
            ui.set_min_height(h);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(RichText::new("Plex libraries").small().color(p.dim));
            });
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                let mut counts = vec![0usize; self.data.libraries.len()];
                for i in self.data.items.iter().filter(|i| i.plays == 0) {
                    counts[i.lib] += 1;
                }
                let mut pick = None;
                for n in 0..=counts.len() {
                    let lib = n.checked_sub(1);
                    let (name, count) = match lib {
                        None => ("All libraries", counts.iter().sum()),
                        Some(l) => (self.data.libraries[l].title.as_str(), counts[l]),
                    };
                    let on = !self.show_settings && self.lib == lib;
                    if nav(ui, &p, name, self.loaded.then(|| count.to_string()), on) {
                        pick = Some(lib);
                    }
                }
                if let Some(l) = pick {
                    self.lib = l;
                    self.show_settings = false;
                    self.changed();
                    // Connections were changed in Settings, so load again.
                    let s = &self.settings.servers;
                    if *s != self.used && s.plex.is_set() && s.tautulli.is_set() {
                        self.refresh();
                    }
                }
                if self.loaded {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(RichText::new("Coloured number: never watched").small().color(p.dim));
                    });
                }
            });
        });
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let t = match self.data.since {
                0 => String::new(),
                s => format!("Watch history since {}", util::date(s)),
            };
            ui.label(RichText::new(t).small().color(p.dim)).on_hover_text("Tautulli can't know about anything watched before this date.");
        });
        if let Some(r) = &self.release {
            if nav(ui, &p, &format!("Update to {}", r.version), None, false) {
                self.show_settings = true;
            }
        }
        if nav(ui, &p, "Settings", None, self.show_settings) {
            self.show_settings = true;
            self.menu = None;
        }
    }

    fn library_page(&mut self, ui: &mut Ui) {
        let p = self.pal;
        if self.dirty {
            self.rebuild();
        }
        // Heading, with the buttons on the right.
        let title = self.lib.and_then(|l| self.data.libraries.get(l)).map(|l| l.title.clone()).unwrap_or_else(|| "All libraries".into());
        let n = self.rows.len();
        let what = match self.tab {
            Tab::Never => " never watched",
            Tab::Watched => " watched",
            Tab::All => "",
        };
        let summary = if self.loaded { format!("{}{what}, using {}", titles(n), util::size(self.rows_size)) } else { String::new() };
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let busy = self.loading.is_some() || self.deleting.is_some() || !self.linking.is_empty();
                if ui.add_enabled_ui(!busy, |ui| widgets::primary(ui, &p, "Refresh")).inner.clicked() {
                    self.refresh();
                }
                // Grey until something that can be deleted is ticked.
                let able = if busy { 0 } else { self.data.items.iter().filter(|i| i.link.is_some() && self.selected.contains(&i.key)).count() };
                if able > 0 {
                    if widgets::danger(ui, &format!("Delete {}", titles(able))).clicked() {
                        self.ask();
                    }
                } else {
                    widgets::off(ui, &p, "Delete titles");
                }
                if let Some(s) = &self.loading {
                    ui.label(RichText::new(s).color(p.dim));
                    ui.spinner();
                }
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(egui::Label::new(RichText::new(title).heading()).truncate());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().interact_size.y = 18.0;
                        ui.add(egui::Label::new(RichText::new(summary).color(p.dim)).truncate());
                        if self.hide.values().any(|h| !h.is_empty()) && ui.link("Clear column filters").clicked() {
                            self.hide.clear();
                            self.changed();
                        }
                    });
                });
            });
        });
        ui.add_space(8.0);
        // One row in a wide window, two in a narrow one.
        let wide = ui.available_width() > 880.0;
        ui.horizontal(|ui| {
            let counts = self.loaded.then_some(self.counts);
            if widgets::tabs(ui, &p, &mut self.tab, &[(Tab::Never, "Never watched"), (Tab::Watched, "Watched"), (Tab::All, "Everything")], counts) {
                self.changed();
            }
            let w = ui.available_width() - if wide { 390.0 } else { 0.0 };
            let e = egui::TextEdit::singleline(&mut self.search)
                .hint_text("Search titles")
                .margin(egui::Margin::symmetric(12.0, 9.0))
                .vertical_align(egui::Align::Center);
            if ui.add_sized([w.max(100.0), 40.0], e).changed() {
                self.changed();
            }
            if wide {
                self.pickers(ui);
            }
        });
        if !wide {
            ui.horizontal(|ui| self.pickers(ui));
        }
        if self.dirty {
            self.rebuild();
        }
        ui.add_space(6.0);
        if !self.loaded {
            let t = if self.loading.is_some() { "Reading your libraries. The first load can take a few minutes." } else { "Add your Plex and Tautulli details in Settings to get started." };
            ui.add_space(40.0);
            ui.label(RichText::new(t).color(p.dim));
        } else if self.rows.is_empty() {
            ui.add_space(40.0);
            ui.label(RichText::new("Nothing matches. Try another library, or clear the search and filters.").color(p.dim));
        } else if self.settings.view == View::Posters {
            self.grid(ui);
        } else {
            self.table(ui);
        }
    }

    /// When it was added, and how to show the titles.
    fn pickers(&mut self, ui: &mut Ui) {
        let ages = [(0, "Added any time"), (6, "Added over 6 months ago"), (12, "Added over a year ago")];
        let before = self.age;
        egui::ComboBox::from_id_salt("age")
            .width(210.0)
            .selected_text(ages.iter().find(|a| a.0 == self.age).map_or("", |a| a.1))
            .show_ui(ui, |ui| ages.iter().for_each(|a| drop(ui.selectable_value(&mut self.age, a.0, a.1))));
        if before != self.age {
            self.changed();
        }
        let views = [(View::List, "List view"), (View::Compact, "Compact view"), (View::Posters, "Poster view")];
        let before = self.settings.view;
        egui::ComboBox::from_id_salt("view")
            .width(150.0)
            .selected_text(views[self.settings.view as usize].1)
            .show_ui(ui, |ui| views.iter().for_each(|v| drop(ui.selectable_value(&mut self.settings.view, v.0, v.1))));
        if before != self.settings.view {
            self.save_settings();
        }
    }

    fn table(&mut self, ui: &mut Ui) {
        let p = self.pal;
        let row_h = if self.settings.view == View::Compact { 30.0 } else { 44.0 };
        egui::ScrollArea::horizontal().drag_to_scroll(false).auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().max(1120.0);
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let total: f32 = COLS.iter().map(|c| c.2).sum();
            let unit = (width - TICK - 24.0) / total;
            // Left edge and width of each column.
            let mut x = TICK;
            let spots: Vec<(f32, f32)> = COLS
                .iter()
                .map(|c| {
                    let s = (x, c.2 * unit - 12.0);
                    x += c.2 * unit;
                    s
                })
                .collect();

            let (head, _) = ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
            for ((col, label, _), (x, w)) in COLS.iter().zip(&spots) {
                let r = Rect::from_min_size(head.min + vec2(*x, 0.0), vec2(*w, head.height()));
                let resp = ui.interact(r, egui::Id::new(("col", *label)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let can = !matches!(col, Col::Title | Col::Size | Col::Plays);
                let resp = resp.on_hover_text(if can { "Click to sort, right-click to filter" } else { "Click to sort" });
                if can && resp.secondary_clicked() {
                    self.menu = Some((*col, r.left_bottom() + vec2(-12.0, 4.0), true));
                }
                let on = self.sort == *col;
                let filtered = self.filtered(*col);
                let c = if filtered { p.accent_text } else if on || resp.hovered() { p.text } else { p.dim };
                let end = widgets::cell(ui, r, label, if filtered { bold(13.0) } else { FontId::proportional(13.0) }, c);
                if on {
                    let m = pos2(r.left() + end + 8.0, r.center().y);
                    let k = if self.desc { 1.0 } else { -1.0 };
                    let tri = vec![m + vec2(-4.0, -2.0 * k), m + vec2(4.0, -2.0 * k), m + vec2(0.0, 3.0 * k)];
                    ui.painter().add(egui::Shape::convex_polygon(tri, c, Stroke::NONE));
                }
                if resp.clicked() {
                    self.desc = if on { !self.desc } else { !matches!(col, Col::Title | Col::Library | Col::Video | Col::Audio | Col::Manager) };
                    self.sort = *col;
                    self.dirty = true;
                }
            }
            ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0_f32, p.line));

            let n = self.rows.len();
            let mut link = None;
            egui::ScrollArea::vertical().drag_to_scroll(false).auto_shrink([false, false]).show_rows(ui, row_h, n, |ui, range| {
                for i in range {
                    let it = &self.data.items[self.rows[i]];
                    let (r, _) = ui.allocate_exact_size(vec2(width - 16.0, row_h), Sense::hover());
                    if self.selected.contains(&it.key) {
                        ui.painter().rect_filled(r, 0.0, p.seg);
                    }
                    ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0_f32, p.row));
                    tick(ui, &p, it, &mut self.selected, Rect::from_center_size(pos2(r.left() + 18.0, r.center().y), vec2(20.0, 20.0)));
                    for ((col, ..), (x, w)) in COLS.iter().zip(&spots) {
                        let c = Rect::from_min_size(r.min + vec2(*x, 0.0), vec2(*w, row_h));
                        let f = FontId::proportional(14.0);
                        let put = |t: &str| {
                            widgets::cell(ui, c, t, f.clone(), p.dim);
                        };
                        match col {
                            Col::Title => {
                                let y = if it.year > 0 { 42.0 } else { 0.0 };
                                let end = widgets::cell(ui, c.with_max_x(c.right() - y), &it.title, bold(14.0), p.text);
                                if it.year > 0 {
                                    widgets::cell(ui, c.with_min_x(c.left() + end + 7.0), &it.year.to_string(), f, p.dim);
                                }
                            }
                            Col::Library => put(self.data.libraries.get(it.lib).map_or("", |l| &l.title)),
                            Col::Added => put(&util::date(it.added)),
                            Col::Size => put(&util::size(it.size)),
                            Col::Video => put(&it.video),
                            Col::Audio => put(&it.audio),
                            Col::Channels => put(&it.channels),
                            Col::Plays => put(&it.plays.to_string()),
                            Col::Last => {
                                widgets::cell(ui, c, &last(it), f, if it.plays == 0 { p.accent_text } else { p.dim });
                            }
                            Col::Manager if self.linking.contains(&it.key) => put("Linking…"),
                            Col::Manager if it.can_link && it.link.is_none() => {
                                let b = Rect::from_center_size(pos2(c.left() + 29.0, c.center().y), vec2(58.0, 26.0));
                                let resp = ui.interact(b, egui::Id::new(("link", &it.key)), Sense::click());
                                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Link {}", it.title)));
                                ui.painter().rect(b, 6.0, if resp.hovered() { p.on } else { Color32::TRANSPARENT }, Stroke::new(1.0_f32, p.accent_text));
                                ui.painter().text(b.center(), Align2::CENTER_CENTER, "Link", bold(14.0), p.accent_text);
                                let to = if it.kind == Kind::Movie { "Radarr" } else { "Sonarr" };
                                if resp.on_hover_text(format!("{}. Click to add it to {to}", it.why)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    link = Some(it.key.clone());
                                }
                            }
                            Col::Manager => {
                                put(manager(it));
                                if !it.why.is_empty() && it.link.is_none() {
                                    ui.interact(c, egui::Id::new(("why", &it.key)), Sense::hover()).on_hover_text(&it.why);
                                }
                            }
                        }
                    }
                }
            });
            if let Some(k) = link {
                self.start_link(vec![k]);
            }
        });
    }

    fn grid(&mut self, ui: &mut Ui) {
        let p = self.pal;
        let gap = 18.0;
        let avail = ui.available_width() - 18.0;
        let cols = (((avail + gap) / 178.0) as usize).max(1);
        let w = (avail + gap) / cols as f32 - gap;
        let (ph, h) = (w * 1.5, w * 1.5 + 78.0);
        let rows = self.rows.len().div_ceil(cols);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        egui::ScrollArea::vertical().drag_to_scroll(false).auto_shrink([false, false]).show_rows(ui, h, rows, |ui, range| {
            for row in range {
                let (line, _) = ui.allocate_exact_size(vec2(avail, h), Sense::hover());
                for c in 0..cols {
                    let Some(&n) = self.rows.get(row * cols + c) else { break };
                    let it = &self.data.items[n];
                    let r = Rect::from_min_size(line.min + vec2(c as f32 * (w + gap), 4.0), vec2(w, ph));
                    let tint = [0x7a3146, 0x47398a, 0x1c606b, 0x3f5578][it.lib % 4];
                    match self.posters.get(&self.settings.servers.plex, &it.thumb) {
                        Some(t) => {
                            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                            let mut m = egui::epaint::RectShape::filled(r, 10.0, Color32::WHITE);
                            m.fill_texture_id = t.id();
                            m.uv = uv;
                            ui.painter().add(m);
                        }
                        None => {
                            ui.painter().rect_filled(r, 10.0, theme::hex(tint));
                            let g = ui.painter().layout(it.title.clone(), bold(18.0), Color32::WHITE, w - 28.0);
                            let at = pos2(r.left() + 14.0, (r.bottom() - 14.0 - g.size().y).max(r.top() + 40.0));
                            ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).galley(at, g, Color32::WHITE);
                        }
                    }
                    if self.selected.contains(&it.key) {
                        ui.painter().rect_stroke(r, 10.0, Stroke::new(3.0_f32, p.accent));
                    }
                    let hit = ui.interact(r, egui::Id::new(("poster", &it.key)), Sense::click()).on_hover_text(&it.title);
                    if hit.clicked() && !self.selected.remove(&it.key) {
                        self.selected.insert(it.key.clone());
                    }
                    let box_r = Rect::from_min_size(pos2(r.right() - 32.0, r.top() + 10.0), vec2(22.0, 22.0));
                    ui.painter().rect_filled(box_r.expand(3.0), 6.0, Color32::from_black_alpha(150));
                    tick(ui, &p, it, &mut self.selected, box_r);
                    let codec = if it.channels == "Mixed" || it.video == "Mixed" { "Mixed formats".to_string() } else { format!("{} {} {}", it.video, it.audio, it.channels) };
                    let year = if it.year > 0 { format!("{}, ", it.year) } else { String::new() };
                    let seen = if it.plays == 0 { "Never watched".to_string() } else { format!("Watched {}", util::date(it.last)) };
                    for (k, (t, c)) in [(format!("{year}{}", util::size(it.size)), p.dim), (codec, p.dim), (seen, if it.plays == 0 { p.accent_text } else { p.dim })].iter().enumerate() {
                        let l = Rect::from_min_size(pos2(r.left(), r.bottom() + 5.0 + k as f32 * 19.0), vec2(w, 19.0));
                        widgets::cell(ui, l, t, FontId::proportional(13.0), *c);
                    }
                }
            }
        });
    }

    /// Open the delete warning for everything that's ticked.
    fn ask(&mut self) {
        let mut picks: Vec<Pick> = self
            .rows
            .iter()
            .map(|&n| &self.data.items[n])
            .filter(|i| self.selected.contains(&i.key))
            .filter_map(|i| {
                Some(Pick { key: i.key.clone(), title: i.title.clone(), kind: i.kind, watched: i.plays > 0, last: last(i), link: i.link.clone()? })
            })
            .collect();
        picks.sort_by_key(|p| std::cmp::Reverse(p.link.size));
        let stuck: Vec<&str> = self.rows.iter().map(|&n| &self.data.items[n]).filter(|i| i.link.is_none() && self.selected.contains(&i.key)).map(|i| i.title.as_str()).collect();
        self.staying = match stuck.len() {
            0 => String::new(),
            n if n > 3 => format!("Not deleted, as they aren't linked to Sonarr or Radarr: {} and {} more.", stuck[..3].join(", "), n - 3),
            _ => format!("Not deleted, as not linked to Sonarr or Radarr: {}.", stuck.join(", ")),
        };
        self.block = true;
        self.asking = (!picks.is_empty()).then_some(picks);
    }

    fn warning(&mut self, ctx: &egui::Context) {
        let p = self.pal;
        let Some(picks) = &self.asking else { return };
        let (n, total) = (titles(picks.len()), picks.iter().map(|k| k.link.size).sum());
        let watched = picks.iter().filter(|k| k.watched).count();
        let screen = dim(ctx);
        let (mut go, mut cancel) = (false, false);
        let list = (picks.len() as f32 * 64.0).min(320.0).min(screen.height() - 330.0).max(90.0);
        dialog(ctx, &p, "warning", |ui| {
                ui.label(RichText::new(format!("Delete {n} and free {}?", util::size(total))).font(bold(21.0)));
                ui.label(RichText::new("This removes the titles below from Sonarr or Radarr and deletes their files from the server. It can't be undone here.").color(p.soft));
                ui.separator();
                egui::ScrollArea::vertical().max_height(list).min_scrolled_height(list).auto_shrink([false, true]).show(ui, |ui| {
                    for k in picks {
                        ui.horizontal(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.add_space(8.0);
                                ui.label(RichText::new(format!("{}, {}", k.link.manager.name(), util::size(k.link.size))).color(p.soft));
                                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.add(egui::Label::new(RichText::new(&k.title).font(bold(14.0))).truncate());
                                    let what = if k.kind == Kind::Movie { "Film" } else { "Whole series" };
                                    ui.label(RichText::new(format!("{what}. Last watched: {}", k.last)).size(13.0).color(p.dim));
                                });
                            });
                        });
                        ui.separator();
                    }
                });
                if !self.staying.is_empty() {
                    ui.label(RichText::new(&self.staying).color(p.soft));
                }
                if watched > 0 {
                    let have = if watched == 1 { "has" } else { "have" };
                    ui.label(RichText::new(format!("{watched} of these {have} been watched.")).color(p.accent_text));
                }
                widgets::switch(ui, &p, &mut self.block, "Stop import lists adding them back");
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    go = widgets::danger(ui, &format!("Delete {n}")).clicked();
                    cancel = widgets::plain(ui, &p, "Cancel").clicked();
                });
        });
        if cancel || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.asking = None;
        } else if go {
            self.start_delete();
        }
    }

    /// Progress while titles are deleted, then how it went.
    fn progress(&mut self, ctx: &egui::Context) {
        let p = self.pal;
        let Some(d) = &self.deleting else { return };
        let screen = dim(ctx);
        let total = d.list.len();
        let done = d.list.iter().filter(|l| l.4.is_some()).count();
        let (good, freed) = d.list.iter().filter(|l| matches!(l.4, Some(Ok(())))).fold((0, 0), |a, l| (a.0 + 1, a.1 + l.2));
        let stopping = d.stop.load(Sync::Relaxed);
        let mut close = false;
        dialog(ctx, &p, "progress", |ui| {
            let (head, text) = if d.over {
                let kept = total - good;
                let more = if kept > 0 { format!(" {} not deleted.", titles(kept)) } else { String::new() };
                (format!("{} deleted", titles(good)), format!("{} freed.{more}", util::size(freed)))
            } else {
                (format!("Deleting {} of {total}", (done + 1).min(total)), format!("{} of {} freed so far", util::size(freed), util::size(d.list.iter().map(|l| l.2).sum())))
            };
            ui.label(RichText::new(head).font(bold(21.0)));
            ui.label(RichText::new(text).color(p.soft));
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
            ui.painter().rect(bar, 7.0, p.seg, Stroke::new(1.0_f32, p.line));
            let part = done as f32 / total.max(1) as f32;
            if part > 0.0 {
                ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * part).max(14.0), 14.0)), 7.0, p.accent);
            }
            ui.add_space(4.0);
            ui.separator();
            let h = (total as f32 * 46.0).min(320.0).min(screen.height() - 300.0).max(90.0);
            egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h).auto_shrink([false, true]).show(ui, |ui| {
                for (n, (_, title, size, by, result)) in d.list.iter().enumerate() {
                    let (state, c) = match result {
                        Some(Ok(())) => ("Deleted".to_string(), p.accent_text),
                        Some(Err(_)) => ("Failed".into(), p.red),
                        None if d.over => ("Kept".into(), p.dim),
                        None if n == done => (format!("Deleting from {by}"), p.text),
                        None => ("Waiting".into(), p.dim),
                    };
                    let row = ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(8.0);
                            ui.label(RichText::new(state).color(c));
                            ui.label(RichText::new(util::size(*size)).color(p.dim));
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(RichText::new(title).font(bold(14.0))).truncate());
                            });
                        });
                    });
                    if n == done && !d.over {
                        row.response.scroll_to_me(None);
                    }
                    if let Some(Err(e)) = result {
                        ui.add(egui::Label::new(RichText::new(e).size(13.0).color(p.red)).wrap());
                    }
                    ui.separator();
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if d.over {
                    close = widgets::primary(ui, &p, "Done").clicked();
                } else if stopping {
                    widgets::off(ui, &p, "Stopping after this one");
                } else if widgets::plain(ui, &p, "Stop after this one").clicked() {
                    d.stop.store(true, Sync::Relaxed);
                }
            });
        });
        if close {
            self.deleting = None;
        }
    }

    /// How many titles are ticked, fixed to the bottom of the window.
    fn ticked_bar(&mut self, ui: &mut Ui) {
        let p = self.pal;
        let picked: Vec<&Item> = self.data.items.iter().filter(|i| self.selected.contains(&i.key)).collect();
        let stuck: Vec<&&Item> = picked.iter().filter(|i| i.link.is_none()).collect();
        let size = picked.iter().map(|i| i.size).sum();
        let can: Vec<String> = stuck.iter().filter(|i| i.can_link && !self.linking.contains(&i.key)).map(|i| i.key.clone()).collect();
        let (mut clear, mut link) = (false, false);
        egui::Frame::none().fill(p.panel).stroke(Stroke::new(1.0_f32, p.line)).rounding(10.0).inner_margin(egui::Margin { left: 12.0, right: 8.0, top: 6.0, bottom: 6.0 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                let g = ui.painter().layout_no_wrap(picked.len().to_string(), bold(15.0), theme::INK);
                let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 18.0, 28.0), Sense::hover());
                ui.painter().rect_filled(r, 6.0, p.accent);
                ui.painter().galley(r.center() - g.size() / 2.0, g, theme::INK);
                ui.label(format!("ticked, {}", util::size(size)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    clear = widgets::plain(ui, &p, "Clear ticks").clicked();
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        if !can.is_empty() {
                            link = widgets::outline(ui, &p, &format!("Link {}", titles(can.len()))).clicked();
                        } else if !self.linking.is_empty() {
                            ui.spinner();
                            ui.label(format!("Linking, {} to go", self.linking.len()));
                        }
                        if let Some(first) = stuck.first() {
                            let same = stuck.iter().all(|i| i.why == first.why);
                            let why = if same && !first.why.is_empty() { first.why.as_str() } else { "not linked to Sonarr or Radarr" };
                            ui.add(egui::Label::new(RichText::new(format!("{} can't be deleted from here: {why}", stuck.len())).color(p.dim)).truncate());
                        }
                    });
                });
            });
        });
        if link {
            self.start_link(can);
        }
        if clear {
            self.selected.clear();
        }
    }

    /// The list that opens when you right-click a heading.
    fn filter_menu(&mut self, ctx: &egui::Context) {
        let p = self.pal;
        let Some((col, at, fresh)) = self.menu else { return };
        // Every value in this library and tab, counted with the other filters on.
        let mut counts: HashMap<String, usize> = HashMap::new();
        for i in &self.data.items {
            let here = self.lib.is_none_or(|l| i.lib == l) && (self.tab == Tab::All || (self.tab == Tab::Never) == (i.plays == 0));
            if let (true, Some(v)) = (here, self.value(i, col)) {
                *counts.entry(v).or_default() += usize::from(self.shown(i, Some(col)));
            }
        }
        let mut list: Vec<(String, usize)> = counts.into_iter().collect();
        if matches!(col, Col::Added | Col::Last) {
            list.sort_by(|a, b| b.0.cmp(&a.0));
        } else {
            list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        }
        let hidden = self.hide.entry(col).or_default();
        let before = hidden.clone();
        let area = egui::Area::new("filter".into()).order(egui::Order::Foreground).fixed_pos(at).constrain(true).show(ctx, |ui| {
            egui::Frame::popup(&ctx.style()).fill(p.panel).inner_margin(egui::Margin::same(10.0)).show(ui, |ui| {
                ui.set_width(236.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.spacing_mut().interact_size.y = 32.0;
                let mut all = hidden.is_empty();
                if ui.checkbox(&mut all, RichText::new("Show all").font(bold(14.0))).changed() {
                    *hidden = if all { HashSet::new() } else { list.iter().map(|l| l.0.clone()).collect() };
                }
                ui.separator();
                egui::ScrollArea::vertical().max_height(330.0).min_scrolled_height(330.0).show(ui, |ui| {
                    for (v, n) in &list {
                        ui.horizontal(|ui| {
                            let mut on = !hidden.contains(v);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.add_space(6.0);
                                ui.label(RichText::new(n.to_string()).color(p.dim));
                                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                    if ui.checkbox(&mut on, v.as_str()).changed() {
                                        if on {
                                            hidden.remove(v);
                                        } else {
                                            hidden.insert(v.clone());
                                        }
                                    }
                                });
                            });
                        });
                    }
                });
            });
        });
        if *hidden != before {
            self.changed();
        }
        let shut = !fresh && (area.response.clicked_elsewhere() || ctx.input(|i| i.key_pressed(egui::Key::Escape)));
        self.menu = (!shut).then_some((col, at, false));
    }
}

/// Darken the window and stop clicks reaching it.
fn dim(ctx: &egui::Context) -> Rect {
    let screen = ctx.screen_rect();
    egui::Area::new("dim".into()).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        ui.allocate_rect(screen, Sense::click_and_drag());
        ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(170));
    });
    screen
}

/// A box in the middle of the window.
fn dialog(ctx: &egui::Context, p: &Pal, id: &str, add: impl FnOnce(&mut Ui)) {
    egui::Window::new(id)
        .title_bar(false)
        .resizable(false)
        .movable(false)
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .fixed_size([540.0, 0.0])
        .frame(egui::Frame::window(&ctx.style()).fill(p.panel).inner_margin(egui::Margin::same(26.0)))
        .show(ctx, |ui| {
            ui.set_width(540.0);
            add(ui);
        });
}

/// A line in the left-hand menu.
fn nav(ui: &mut Ui, p: &Pal, label: &str, count: Option<String>, on: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, label));
    if on || resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 8.0, if on { p.on } else { p.seg });
    }
    let mut right = r.right() - 12.0;
    if let Some(c) = count {
        let t = ui.painter().text(pos2(right, r.center().y), Align2::RIGHT_CENTER, c, FontId::proportional(14.0), p.accent_text);
        right = t.left() - 8.0;
    }
    let text = Rect::from_min_max(pos2(r.left() + 12.0, r.top()), pos2(right, r.bottom()));
    widgets::cell(ui, text, label, FontId::proportional(14.0), if on { p.text } else { p.soft });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The tick box for a title.
fn tick(ui: &mut Ui, p: &Pal, it: &Item, selected: &mut HashSet<String>, r: Rect) {
    let on = selected.contains(&it.key);
    let resp = ui.interact(r.expand(9.0), egui::Id::new(("tick", &it.key)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, &it.title));
    let b = r.shrink(1.0);
    let pt = ui.painter();
    if on {
        pt.rect_filled(b, 4.0, p.accent);
        let m = b.center();
        pt.add(egui::Shape::line(vec![m + vec2(-4.5, 0.0), m + vec2(-1.5, 3.5), m + vec2(5.0, -3.5)], Stroke::new(2.0_f32, theme::INK)));
    } else {
        pt.rect_stroke(b, 4.0, Stroke::new(1.5_f32, if resp.hovered() { p.text } else { p.dim }));
    }
    if resp.clicked() && !selected.remove(&it.key) {
        selected.insert(it.key.clone());
    }
}

fn is_dark(m: Mode) -> bool {
    match m {
        Mode::Dark => true,
        Mode::Light => false,
        Mode::Auto => !platform::system_light().unwrap_or(false),
    }
}

fn manager(i: &Item) -> &'static str {
    i.link.as_ref().map_or("Not linked", |l| l.manager.name())
}

fn last(i: &Item) -> String {
    match (i.plays, i.last) {
        (0, _) => "Never".into(),
        (_, 0) => "Date unknown".into(),
        (_, t) => util::date(t),
    }
}

pub fn titles(n: usize) -> String {
    if n == 1 {
        "1 title".into()
    } else {
        format!("{n} titles")
    }
}

/// "The Salt Road" sorts under S.
fn sort_title(t: &str) -> String {
    let l = t.to_lowercase();
    ["the ", "a ", "an "].iter().find_map(|a| l.strip_prefix(a)).unwrap_or(&l).to_string()
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame(ctx);
    }
}

impl App {
    fn frame(&mut self, ctx: &egui::Context) {
        self.poll();
        self.posters.tick(ctx);
        // Auto mode follows Windows while the app is open.
        if self.theme_at.elapsed() >= Duration::from_secs(2) {
            self.theme_at = Instant::now();
            self.auto_dark = is_dark(Mode::Auto);
        }
        let dark = match self.settings.mode {
            Mode::Auto => {
                ctx.request_repaint_after(Duration::from_secs(3));
                self.auto_dark
            }
            m => is_dark(m),
        };
        let pal = theme::palette(dark, self.settings.accent);
        if pal != self.pal {
            self.pal = pal;
            theme::apply(ctx, &pal);
        }
        let p = self.pal;
        egui::SidePanel::left("side")
            .exact_width(236.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::none().fill(p.side).inner_margin(egui::Margin { left: 10.0, right: 10.0, top: 4.0, bottom: 12.0 }))
            .show(ctx, |ui| self.sidebar(ui));
        egui::TopBottomPanel::top("top")
            .exact_height(36.0)
            .show_separator_line(false)
            .frame(egui::Frame::none().fill(p.bg))
            .show(ctx, |ui| {
                let r = ui.max_rect();
                widgets::window_buttons(ui, &p, r);
            });
        if !self.show_settings && !self.selected.is_empty() {
            egui::TopBottomPanel::bottom("ticked")
                .show_separator_line(false)
                .frame(egui::Frame::none().fill(p.bg).inner_margin(egui::Margin { left: 30.0, right: 24.0, top: 4.0, bottom: 12.0 }))
                .show(ctx, |ui| self.ticked_bar(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(p.bg).inner_margin(egui::Margin { left: 30.0, right: 24.0, top: 12.0, bottom: 14.0 }))
            .show(ctx, |ui| {
                if !self.error.is_empty() {
                    let mut close = false;
                    egui::Frame::none().fill(p.panel).stroke(Stroke::new(1.0_f32, p.red)).rounding(8.0).inner_margin(egui::Margin::symmetric(14.0, 8.0)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let w = ui.available_width() - 110.0;
                            ui.vertical(|ui| {
                                ui.set_width(w);
                                egui::ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                                    ui.add(egui::Label::new(RichText::new(&self.error).color(p.red)).wrap());
                                });
                            });
                            close = widgets::plain(ui, &p, "Dismiss").clicked();
                        });
                    });
                    if close {
                        self.error.clear();
                    }
                    ui.add_space(6.0);
                }
                if self.show_settings {
                    self.settings_page(ui);
                } else {
                    self.library_page(ui);
                }
            });
        self.filter_menu(ctx);
        self.warning(ctx);
        self.progress(ctx);
        self.link_warning(ctx);
        widgets::window_edges(ctx, &p);
    }
}

#[cfg(test)]
#[path = "ui_test.rs"]
mod ui_test;
