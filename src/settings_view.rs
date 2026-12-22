//! The Settings page.

use crate::app::{titles, App};
use crate::settings::{Mode, View};
use crate::theme::{bold, hex, ACCENTS};
use crate::{platform, update, widgets};
use eframe::egui::{self, vec2, Color32, RichText, Sense, Stroke, Ui};
use fmm_core::api::{pick_profile, Server, Service};
use fmm_core::model::{Kind, Library};
use fmm_core::log;
use std::sync::atomic::Ordering;

/// The chosen anime library's key, or one with "anime" in its name, or "none".
pub fn anime_library(chosen: &str, libs: &[Library]) -> String {
    if !chosen.is_empty() {
        return chosen.to_string();
    }
    libs.iter().find(|l| l.kind == Kind::Show && l.title.to_lowercase().contains("anime")).map_or("none".into(), |l| l.key.clone())
}

fn section(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).font(bold(18.0)));
    ui.add_space(4.0);
}

fn rule(ui: &mut Ui) {
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);
}

impl App {
    pub fn settings_page(&mut self, ui: &mut Ui) {
        ui.heading("Settings");
        ui.add_space(14.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width() - 14.0;
            if w > 820.0 {
                ui.horizontal_top(|ui| {
                    let col = (w - 48.0) / 2.0;
                    ui.vertical(|ui| {
                        ui.set_width(col);
                        self.general(ui);
                    });
                    ui.add_space(38.0);
                    ui.vertical(|ui| {
                        ui.set_width(col);
                        self.connections(ui);
                    });
                });
            } else {
                ui.set_width(w);
                self.connections(ui);
                rule(ui);
                self.general(ui);
            }
        });
    }

    fn general(&mut self, ui: &mut Ui) {
        let p = self.pal;
        let before = self.settings.clone();
        section(ui, "Appearance");
        ui.label(RichText::new("Mode").color(p.dim));
        widgets::segments(ui, &p, &mut self.settings.mode, &[(Mode::Auto, "Auto"), (Mode::Dark, "Dark"), (Mode::Light, "Light")]);
        ui.label(RichText::new("View").color(p.dim));
        widgets::segments(ui, &p, &mut self.settings.view, &[(View::List, "List"), (View::Compact, "Compact"), (View::Posters, "Posters")]);
        ui.label(RichText::new("Accent colour").color(p.dim));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (n, (name, c, _)) in ACCENTS.iter().enumerate() {
                let on = self.settings.accent == n;
                let b = egui::Button::new(RichText::new(format!("      {name}")).color(p.text))
                    .fill(Color32::TRANSPARENT)
                    .stroke(if on { Stroke::new(2.0_f32, p.accent_text) } else { Stroke::new(1.0_f32, p.line) })
                    .min_size(vec2(0.0, 40.0));
                let r = ui.add(b);
                ui.painter().circle_filled(egui::pos2(r.rect.left() + 22.0, r.rect.center().y), 8.0, hex(*c));
                if r.clicked() {
                    self.settings.accent = n;
                }
            }
        });
        rule(ui);

        self.linking(ui);
        rule(ui);

        section(ui, "Updates");
        widgets::switch(ui, &p, &mut self.settings.check_updates, "Check GitHub for updates when the app opens");
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled_ui(!self.checking, |ui| widgets::primary(ui, &p, "Check for updates")).inner.clicked() {
                self.check_updates(true);
            }
            if let Some(((url, name), sha256)) = self.release.as_ref().and_then(|r| Some((r.installer.clone()?, r.sha256.clone()))) {
                if ui.add_enabled_ui(!self.checking, |ui| widgets::plain(ui, &p, "Download and install")).inner.clicked() {
                    self.install_update(url, name, sha256);
                }
            }
        });
        let status = if self.update_text.is_empty() { format!("Version {}", update::current()) } else { self.update_text.clone() };
        ui.label(RichText::new(status).color(p.dim));
        rule(ui);

        section(ui, "Logs");
        if widgets::switch(ui, &p, &mut self.settings.logs, "Turn on logs") {
            log::set(true);
            log::write(if self.settings.logs { "Logs turned on" } else { "Logs turned off" });
            log::set(self.settings.logs);
        }
        ui.label(RichText::new("Helps find out what went wrong. Tokens and API keys are never written to the log.").color(p.dim));
        if widgets::plain(ui, &p, "Open log folder").clicked() {
            let d = log::dir();
            match std::fs::create_dir_all(&d) {
                Ok(()) => platform::open(&d.display().to_string()),
                Err(e) => self.error = format!("Couldn't open the log folder: {e}"),
            }
        }
        rule(ui);

        section(ui, "About");
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            self.paint_logo(ui, r);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new(format!("Flash Media Manager {}", update::current())).font(bold(14.0)));
                ui.label(RichText::new("Saving Space. By planetpannett, built by Claude.").color(p.dim));
                ui.label(RichText::new("Not made by or linked to Plex, Tautulli, Sonarr or Radarr.").color(p.dim));
                if ui.link("View on GitHub").clicked() {
                    platform::open(update::PAGE);
                }
            });
        });
        ui.add_space(20.0);
        if self.settings != before {
            self.save_settings();
        }
    }

    /// What to use when a title is added to Sonarr or Radarr.
    fn linking(&mut self, ui: &mut Ui) {
        let p = self.pal;
        section(ui, "Linking");
        ui.label(RichText::new("Used when you press Link on a title. The location is wherever its files are now, and nothing is moved.").color(p.dim));
        let s = &mut self.settings;
        for (name, list, quality, monitor, label) in [
            ("Radarr", &self.data.radarr_profiles, &mut s.radarr_quality, &mut s.radarr_monitor, "Monitor films when linked (Radarr may then download upgrades)"),
            ("Sonarr", &self.data.sonarr_profiles, &mut s.sonarr_quality, &mut s.sonarr_monitor, "Monitor series when linked (Sonarr may then download episodes)"),
        ] {
            ui.add_space(2.0);
            ui.label(RichText::new(name).font(bold(14.0)));
            ui.horizontal(|ui| {
                ui.label(RichText::new("Quality").color(p.dim));
                match pick_profile(list, *quality) {
                    None => drop(ui.label(RichText::new(format!("Connect {name} and refresh to choose")).color(p.dim))),
                    Some(now) => {
                        let mut id = now.0;
                        egui::ComboBox::from_id_salt(("quality", name)).width(220.0).selected_text(&now.1).show_ui(ui, |ui| {
                            for (i, n) in list {
                                ui.selectable_value(&mut id, *i, n);
                            }
                        });
                        if id != now.0 {
                            *quality = id;
                        }
                    }
                }
            });
            widgets::switch(ui, &p, monitor, label);
        }
        let now = anime_library(&self.settings.anime, &self.data.libraries);
        let mut pick = now.clone();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Anime library").color(p.dim));
            let name = |k: &str| self.data.libraries.iter().find(|l| l.key == k).map_or("None".to_string(), |l| l.title.clone());
            egui::ComboBox::from_id_salt("anime").width(220.0).selected_text(name(&now)).show_ui(ui, |ui| {
                ui.selectable_value(&mut pick, "none".to_string(), "None");
                for l in self.data.libraries.iter().filter(|l| l.kind == Kind::Show) {
                    ui.selectable_value(&mut pick, l.key.clone(), &l.title);
                }
            });
        });
        if pick != now {
            self.settings.anime = pick;
        }

        ui.add_space(2.0);
        ui.label(RichText::new("Link a whole library").font(bold(14.0)));
        ui.horizontal(|ui| {
            ui.label(RichText::new("Library").color(p.dim));
            let name = |l: Option<usize>| {
                let t = l.and_then(|l| self.data.libraries.get(l)).map_or("All libraries", |l| &l.title);
                format!("{t} ({})", self.linkable(l).len())
            };
            let mut lib = self.link_lib;
            egui::ComboBox::from_id_salt("link_lib").width(220.0).selected_text(name(lib)).show_ui(ui, |ui| {
                for l in std::iter::once(None).chain((0..self.data.libraries.len()).map(Some)) {
                    ui.selectable_value(&mut lib, l, name(l));
                }
            });
            self.link_lib = lib;
        });
        let n = self.linkable(self.link_lib).len();
        ui.horizontal(|ui| {
            if !self.linking.is_empty() {
                ui.spinner();
                ui.label(format!("Linking, {} to go", self.linking.len()));
                if self.link_stop.load(Ordering::Relaxed) {
                    ui.label(RichText::new("Stopping").color(p.dim));
                } else if widgets::plain(ui, &p, "Stop").clicked() {
                    self.link_stop.store(true, Ordering::Relaxed);
                }
            } else if n == 0 {
                widgets::off(ui, &p, "Nothing to link");
            } else if widgets::outline(ui, &p, &format!("Link {}", titles(n))).clicked() {
                self.ask_link_all();
            }
            if self.linked != (0, 0) {
                let (good, bad) = self.linked;
                let more = if bad > 0 { format!(", {bad} couldn't be") } else { String::new() };
                ui.label(RichText::new(format!("{} linked{more}", titles(good))).color(p.dim));
            }
        });
    }

    fn connections(&mut self, ui: &mut Ui) {
        let p = self.pal;
        section(ui, "Connections");
        for s in Service::ALL {
            let hint = ["http://server:32400", "http://server:8181", "http://server:8989", "http://server:7878"][s as usize];
            let key_hint = if s == Service::Plex { "Plex token" } else { "API key" };
            ui.label(RichText::new(s.name()).font(bold(14.0)));
            let d: &mut Server = match s {
                Service::Plex => &mut self.draft.plex,
                Service::Tautulli => &mut self.draft.tautulli,
                Service::Sonarr => &mut self.draft.sonarr,
                Service::Radarr => &mut self.draft.radarr,
            };
            let mut changed = false;
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 10.0) / 2.0;
                for (text, hint, secret) in [(&mut d.url, hint, false), (&mut d.key, key_hint, true)] {
                    let e = egui::TextEdit::singleline(text)
                        .id_salt((s as usize, secret))
                        .hint_text(hint)
                        .password(secret)
                        .margin(egui::Margin::symmetric(12.0, 9.0))
                        .vertical_align(egui::Align::Center);
                    changed |= ui.add_sized([w, 40.0], e).changed();
                }
            });
            let server = d.clone();
            if changed {
                self.tests.remove(&s);
                self.saved = false;
            }
            ui.horizontal(|ui| {
                let busy = self.testing.contains(&s);
                if ui.add_enabled_ui(!busy, |ui| widgets::plain(ui, &p, "Test")).inner.on_hover_text(format!("Test {}", s.name())).clicked() {
                    self.start_test(s, server);
                }
                if busy {
                    ui.spinner();
                } else {
                    let (text, c) = match self.tests.get(&s) {
                        None => ("Not tested".to_string(), p.dim),
                        Some(Ok(t)) => (t.clone(), p.accent_text),
                        Some(Err(e)) => (e.clone(), p.red),
                    };
                    ui.add(egui::Label::new(RichText::new(text).color(c)).wrap());
                }
            });
            ui.add_space(12.0);
        }
        if widgets::primary(ui, &p, if self.saved { "Saved" } else { "Save connections" }).clicked() {
            self.save_connections();
        }
        ui.label(RichText::new("Keys are encrypted with your Windows account and stay on this PC.").color(p.dim));
    }
}
