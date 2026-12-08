//! The main window: libraries on the left, titles on the right.

use crate::posters::Posters;
use crate::settings::{Mode, Settings, View};
use crate::theme::{self, bold, Pal};
use crate::update::{self, Release};
use crate::{platform, widgets};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui};
use fmm_core::api::{self, Server, Servers, Service};
use fmm_core::model::{channel_rank, norm, Data, Item, Kind, Link};
use fmm_core::{log, util};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Never,
    Watched,
    All,
}

#[derive(Clone, Copy, PartialEq)]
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
    (Col::Added, "Added", 1.0),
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

struct Deleting {
    total: usize,
    done: usize,
    failed: Vec<String>,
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
    data: Data,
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
    deleting: Option<Deleting>,
    posters: Posters,
    theme_at: Instant,
    auto_dark: bool,
    #[cfg(feature = "shots")]
    shot: usize,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, settings: Settings) -> Self {
        let ctx = cc.egui_ctx.clone();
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
            deleting: None,
            theme_at: Instant::now(),
            auto_dark: is_dark(Mode::Auto),
            settings,
            #[cfg(feature = "shots")]
            shot: 0,
        };
        if cfg!(feature = "shots") {
            return a;
        }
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
        if self.loading.is_some() || self.deleting.is_some() {
            return;
        }
        self.error.clear();
        self.selected.clear();
        self.loading = Some("Connecting".into());
        let s = self.settings.servers.clone();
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
        if self.deleting.is_some() || self.loading.is_some() {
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

    pub fn check_updates(&mut self, asked: bool) {
        self.checking = true;
        if asked {
            self.update_text = "Checking…".into();
        }
        self.background(move |send| send(Msg::Release(asked, update::latest())));
    }

    pub fn install_update(&mut self, url: String, name: String) {
        self.checking = true;
        self.update_text = "Downloading the new version…".into();
        self.background(move |send| send(Msg::Installing(update::install(&url, &name))));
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
                    d.done += 1;
                    let title = self.data.items.iter().find(|i| i.key == key).map(|i| i.title.clone()).unwrap_or_default();
                    match r {
                        Ok(()) => {
                            log::write(&format!("Deleted {title}"));
                            self.data.items.retain(|i| i.key != key);
                            self.dirty = true;
                        }
                        Err(e) => {
                            log::write(&format!("Couldn't delete {title}: {e}"));
                            d.failed.push(format!("{title}: {e}"));
                        }
                    }
                }
                Msg::DeleteDone => {
                    if let Some(d) = self.deleting.take() {
                        self.error = if d.failed.is_empty() { String::new() } else { format!("Couldn't delete:\n{}", d.failed.join("\n")) };
                    }
                    self.asking = None;
                    self.selected.clear();
                }
            }
        }
    }

    fn start_delete(&mut self) {
        let Some(picks) = &self.asking else { return };
        if self.deleting.is_some() || self.loading.is_some() {
            return;
        }
        self.deleting = Some(Deleting { total: picks.len(), done: 0, failed: vec![] });
        let jobs: Vec<(String, Link, String)> = picks
            .iter()
            .filter_map(|p| {
                let it = self.data.items.iter().find(|i| i.key == p.key)?;
                Some((p.key.clone(), p.link.clone(), self.data.libraries.get(it.lib)?.key.clone()))
            })
            .collect();
        let (servers, block) = (self.settings.servers.clone(), self.block);
        self.background(move |send| {
            let mut libs = HashSet::new();
            for (key, link, lib) in jobs {
                let r = api::delete(&servers, &link, block);
                if r.is_ok() {
                    libs.insert(lib);
                }
                send(Msg::Deleted(key, r));
            }
            for l in libs {
                let _ = api::plex_rescan(&servers.plex, &l);
            }
            send(Msg::DeleteDone);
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
                self.lib.map_or(true, |l| i.lib == l)
                    && match self.tab {
                        Tab::Never => i.plays == 0,
                        Tab::Watched => i.plays > 0,
                        Tab::All => true,
                    }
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
        self.rows_size = rows.iter().map(|&n| d.items[n].size).sum();
        self.rows = rows;
    }

    /// The list is about to show different titles, so forget what was ticked.
    fn changed(&mut self) {
        self.dirty = true;
        self.selected.clear();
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
            self.selected.clear();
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
                let busy = self.loading.is_some() || self.deleting.is_some();
                if ui.add_enabled_ui(!busy, |ui| widgets::primary(ui, &p, "Refresh")).inner.clicked() {
                    self.refresh();
                }
                if !self.selected.is_empty() && !busy {
                    let b = egui::Button::new(RichText::new(format!("Delete {}", titles(self.selected.len()))).font(bold(14.0)).color(p.red))
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::new(1.0_f32, p.red))
                        .min_size(vec2(0.0, 40.0));
                    if ui.add(b).clicked() {
                        self.ask();
                    }
                }
                if let Some(s) = &self.loading {
                    ui.label(RichText::new(s).color(p.dim));
                    ui.spinner();
                }
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(egui::Label::new(RichText::new(title).heading()).truncate());
                    ui.add(egui::Label::new(RichText::new(summary).color(p.dim)).truncate());
                });
            });
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if widgets::segments(ui, &p, &mut self.tab, &[(Tab::Never, "Never watched"), (Tab::Watched, "Watched"), (Tab::All, "Everything")]) {
                self.changed();
            }
            let w = (ui.available_width() - 400.0).clamp(160.0, 900.0);
            let e = egui::TextEdit::singleline(&mut self.search)
                .hint_text("Search titles")
                .margin(egui::Margin::symmetric(12.0, 9.0))
                .vertical_align(egui::Align::Center);
            if ui.add_sized([w, 40.0], e).changed() {
                self.changed();
            }
            let ages = [(0, "Added any time"), (6, "Added over 6 months ago"), (12, "Added over a year ago")];
            let before = self.age;
            egui::ComboBox::from_id_salt("age")
                .width(190.0)
                .selected_text(ages.iter().find(|a| a.0 == self.age).map_or("", |a| a.1))
                .show_ui(ui, |ui| ages.iter().for_each(|a| drop(ui.selectable_value(&mut self.age, a.0, a.1))));
            if before != self.age {
                self.changed();
            }
            let views = [(View::List, "List view"), (View::Compact, "Compact view"), (View::Posters, "Poster view")];
            let before = self.settings.view;
            egui::ComboBox::from_id_salt("view")
                .width(130.0)
                .selected_text(views[self.settings.view as usize].1)
                .show_ui(ui, |ui| views.iter().for_each(|v| drop(ui.selectable_value(&mut self.settings.view, v.0, v.1))));
            if before != self.settings.view {
                self.save_settings();
            }
        });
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
            ui.label(RichText::new("Nothing matches. Try another library or clear the search.").color(p.dim));
        } else if self.settings.view == View::Posters {
            self.grid(ui);
        } else {
            self.table(ui);
        }
    }

    fn table(&mut self, ui: &mut Ui) {
        let p = self.pal;
        let row_h = if self.settings.view == View::Compact { 30.0 } else { 44.0 };
        egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
            let width = ui.available_width().max(1080.0);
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
                let on = self.sort == *col;
                let c = if on || resp.hovered() { p.text } else { p.dim };
                let end = widgets::cell(ui, r, label, FontId::proportional(13.0), c);
                if on {
                    let m = pos2(r.left() + end + 8.0, r.center().y);
                    let k = if self.desc { 1.0 } else { -1.0 };
                    let tri = vec![m + vec2(-4.0, -2.0 * k), m + vec2(4.0, -2.0 * k), m + vec2(0.0, 3.0 * k)];
                    ui.painter().add(egui::Shape::convex_polygon(tri, p.text, Stroke::NONE));
                }
                if resp.clicked() {
                    self.desc = if on { !self.desc } else { !matches!(col, Col::Title | Col::Library | Col::Video | Col::Audio | Col::Manager) };
                    self.sort = *col;
                    self.dirty = true;
                }
            }
            ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0_f32, p.line));

            let n = self.rows.len();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, n, |ui, range| {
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
                        let mut put = |t: &str| drop(widgets::cell(ui, c, t, f.clone(), p.dim));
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
                            Col::Last => drop(widgets::cell(ui, c, &last(it), f, if it.plays == 0 { p.accent_text } else { p.dim })),
                            Col::Manager => put(manager(it)),
                        }
                    }
                }
            });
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
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, h, rows, |ui, range| {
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
                    if hit.clicked() && it.link.is_some() && !self.selected.remove(&it.key) {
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
        self.block = true;
        self.asking = (!picks.is_empty()).then_some(picks);
    }

    fn warning(&mut self, ctx: &egui::Context) {
        let p = self.pal;
        let Some(picks) = &self.asking else { return };
        let (n, total) = (titles(picks.len()), picks.iter().map(|k| k.link.size).sum());
        let watched = picks.iter().filter(|k| k.watched).count();
        // Darken the window and stop clicks reaching it.
        let screen = ctx.screen_rect();
        egui::Area::new("dim".into()).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
            ui.allocate_rect(screen, Sense::click_and_drag());
            ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(170));
        });
        let (mut go, mut cancel) = (false, false);
        egui::Window::new("warning")
            .title_bar(false)
            .resizable(false)
            .movable(false)
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([540.0, 0.0])
            .frame(egui::Frame::window(&ctx.style()).fill(p.panel).inner_margin(egui::Margin::same(26.0)))
            .show(ctx, |ui| {
                ui.set_width(540.0);
                ui.label(RichText::new(format!("Delete {n} and free {}?", util::size(total))).font(bold(21.0)));
                ui.label(RichText::new("This removes the titles below from Sonarr or Radarr and deletes their files from the server. It can't be undone here.").color(p.soft));
                ui.separator();
                egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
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
                if watched > 0 {
                    let have = if watched == 1 { "has" } else { "have" };
                    ui.label(RichText::new(format!("{watched} of these {have} been watched.")).color(p.accent_text));
                }
                if let Some(d) = &self.deleting {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!("Deleting {} of {}", (d.done + 1).min(d.total), d.total));
                    });
                    return;
                }
                widgets::switch(ui, &p, &mut self.block, "Stop import lists adding them back");
                ui.add_space(4.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    go = widgets::danger(ui, &format!("Delete {n}")).clicked();
                    cancel = widgets::plain(ui, &p, "Cancel").clicked();
                });
            });
        if self.deleting.is_none() {
            if cancel || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.asking = None;
            } else if go {
                self.start_delete();
            }
        }
    }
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

/// The tick box for a title. Only titles Sonarr or Radarr look after can be ticked.
fn tick(ui: &mut Ui, p: &Pal, it: &Item, selected: &mut HashSet<String>, r: Rect) {
    let on = selected.contains(&it.key);
    let can = it.link.is_some();
    let resp = ui.interact(r.expand(6.0), egui::Id::new(("tick", &it.key)), if can { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, can, on, &it.title));
    let b = r.shrink(1.0);
    let pt = ui.painter();
    if on {
        pt.rect_filled(b, 4.0, p.accent);
        let m = b.center();
        pt.add(egui::Shape::line(vec![m + vec2(-4.5, 0.0), m + vec2(-1.5, 3.5), m + vec2(5.0, -3.5)], Stroke::new(2.0_f32, theme::INK)));
    } else {
        let c = if !can { p.line.gamma_multiply(0.5) } else if resp.hovered() { p.text } else { p.dim };
        pt.rect_stroke(b, 4.0, Stroke::new(1.5_f32, c));
    }
    if !can {
        resp.on_hover_text("Not linked to Sonarr or Radarr, so it can't be deleted from here.");
    } else if resp.clicked() && !selected.remove(&it.key) {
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

fn titles(n: usize) -> String {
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
        self.warning(ctx);
        widgets::window_edges(ctx, &p);
        #[cfg(feature = "shots")]
        self.take_shots(ctx);
    }
}

/// Steps through the screens with pretend data, saving a picture of each.
#[cfg(feature = "shots")]
impl App {
    fn take_shots(&mut self, ctx: &egui::Context) {
        const NAMES: [&str; 9] = ["list", "delete", "everything", "posters", "settings", "light", "light-settings", "narrow", "narrow-settings"];
        ctx.request_repaint();
        let (n, f) = (self.shot / 20, self.shot % 20);
        if n >= NAMES.len() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if f == 0 {
            match n {
                0 => {
                    self.settings = Settings { mode: Mode::Dark, ..Default::default() };
                    self.data = crate::demo::data();
                    (self.loaded, self.dirty, self.show_settings) = (true, true, false);
                }
                1 => {
                    self.selected = ["0", "5"].map(String::from).into();
                    self.ask();
                }
                2 => {
                    self.asking = None;
                    self.tab = Tab::All;
                    self.changed();
                    self.settings.view = View::Compact;
                    self.selected = ["2"].map(String::from).into();
                }
                3 => {
                    self.tab = Tab::Never;
                    self.dirty = true;
                    self.settings.view = View::Posters;
                }
                4 => {
                    self.show_settings = true;
                    self.draft.plex = Server { url: "http://server:32400".into(), key: "example".into() };
                    self.tests.insert(Service::Plex, Ok("Connected, 4 libraries".into()));
                    self.tests.insert(Service::Sonarr, Err("Nothing answered at that address. Check the port, and that it's running".into()));
                }
                5 => {
                    (self.show_settings, self.settings.view, self.settings.mode, self.settings.accent) = (false, View::List, Mode::Light, 1);
                    self.error = "Sonarr: The token or API key was refused. Its titles can't be deleted until this is fixed.".into();
                }
                6 => self.show_settings = true,
                7 => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(860.0, 560.0)));
                    (self.show_settings, self.settings.mode) = (false, Mode::Dark);
                    self.error.clear();
                }
                _ => self.show_settings = true,
            }
        }
        if f == 12 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
        }
        let img = ctx.input(|i| i.raw.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(i) = img {
            let bytes: Vec<u8> = i.pixels.iter().flat_map(|c| c.to_array()).collect();
            let dir = std::env::var("FMM_SHOTS").unwrap_or_else(|_| ".".into());
            image::save_buffer(format!("{dir}/{}.png", NAMES[n]), &bytes, i.size[0] as u32, i.size[1] as u32, image::ExtendedColorType::Rgba8).unwrap();
        }
        self.shot += 1;
    }
}
