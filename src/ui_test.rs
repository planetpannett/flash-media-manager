//! Runs the real window without a screen: looks at every page with pretend
//! data, clicks through it, and reports text that's cut off or overlapping.

use super::*;
use egui::{Event, PointerButton, RawInput, Shape};

struct Text {
    text: String,
    rect: Rect,
    clip: Rect,
    short: bool,
}

struct Window {
    ctx: egui::Context,
    app: App,
    size: egui::Vec2,
    time: f64,
}

fn collect(s: &Shape, clip: Rect, out: &mut Vec<Text>) {
    match s {
        Shape::Vec(v) => v.iter().for_each(|s| collect(s, clip, out)),
        Shape::Text(t) if !t.galley.job.text.trim().is_empty() => out.push(Text {
            text: t.galley.job.text.clone(),
            rect: t.galley.rect.translate(t.pos.to_vec2()),
            clip,
            short: t.galley.elided,
        }),
        _ => {}
    }
}

impl Window {
    fn new(w: f32, h: f32) -> Self {
        std::env::set_var("FMM_DATA_DIR", std::env::temp_dir().join("fmm-ui-test"));
        let ctx = egui::Context::default();
        let settings = Settings { mode: Mode::Dark, check_updates: false, ..Default::default() };
        let app = App::new(ctx.clone(), settings);
        Self { ctx, app, size: vec2(w, h), time: 0.0 }
    }

    fn demo(w: f32, h: f32) -> Self {
        let mut s = Self::new(w, h);
        s.app.data = crate::demo::data();
        (s.app.loaded, s.app.dirty, s.app.show_settings) = (true, true, false);
        s
    }

    fn step(&mut self, events: Vec<Event>) -> Vec<Text> {
        self.time += 0.1;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)), time: Some(self.time), events, ..Default::default() };
        let app = &mut self.app;
        let out = self.ctx.run(input, |c| app.frame(c));
        let mut v = Vec::new();
        out.shapes.iter().for_each(|s| collect(&s.shape, s.clip_rect, &mut v));
        v.retain(|t| t.rect.intersects(t.clip) && t.clip.is_positive());
        v
    }

    fn see(&mut self) -> Vec<Text> {
        for _ in 0..4 {
            self.step(vec![]);
        }
        self.step(vec![])
    }

    fn has(&mut self, t: &str) -> bool {
        self.see().iter().any(|x| x.text.contains(t))
    }

    fn click_at(&mut self, pos: egui::Pos2) {
        self.press(pos, PointerButton::Primary);
    }

    fn press(&mut self, pos: egui::Pos2, button: PointerButton) {
        let b = |pressed| Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
        self.step(vec![Event::PointerMoved(pos)]);
        self.step(vec![b(true)]);
        self.step(vec![b(false)]);
        self.step(vec![Event::PointerGone]);
    }

    /// Click the last text on screen that matches exactly.
    fn click(&mut self, t: &str) {
        let at = self.see().iter().rev().find(|x| x.text.trim() == t).unwrap_or_else(|| panic!("can't see {t:?}")).rect.center();
        self.click_at(at);
    }

    /// Click a line in the left-hand menu.
    fn menu(&mut self, t: &str) {
        let at = self.see().iter().find(|x| x.text == t && x.rect.left() < 60.0).unwrap_or_else(|| panic!("can't see {t:?}")).rect.center();
        self.click_at(at);
    }

    /// Tick the box on the row with this title.
    fn tick(&mut self, title: &str) {
        let r = self.see().iter().find(|x| x.text == title).unwrap_or_else(|| panic!("can't see {title:?}")).rect;
        self.click_at(pos2(r.left() - 22.0, r.center().y));
    }

    /// Print the page and return its layout faults.
    fn report(&mut self, name: &str, overlap: bool) -> Vec<String> {
        let v = self.see();
        println!("=== {name} ({}x{})", self.size.x, self.size.y);
        let mut bad = Vec::new();
        for (n, t) in v.iter().enumerate() {
            let r = t.rect;
            println!("{:>5.0},{:<4.0} {:>4.0}x{:<3.0}{} {}", r.left(), r.top(), r.width(), r.height(), if t.short { " (short)" } else { "" }, t.text.replace('\n', " / "));
            let seen = t.clip.expand(1.5);
            if r.left() < seen.left() || r.right() > seen.right() {
                bad.push(format!("{name}: cut off sideways: {}", t.text));
            }
            if overlap {
                for o in &v[n + 1..] {
                    let (a, b) = (r.intersect(t.clip).shrink(2.0), o.rect.intersect(o.clip).shrink(2.0));
                    if a.is_positive() && b.is_positive() && a.intersect(b).is_positive() {
                        bad.push(format!("{name}: {:?} overlaps {:?}", t.text, o.text));
                    }
                }
            }
        }
        bad
    }
}

#[test]
fn every_page_fits() {
    let mut bad = Vec::new();
    for (w, h) in [(1440.0, 900.0), (860.0, 560.0)] {
        let mut s = Window::new(w, h);
        s.app.tests.insert(Service::Sonarr, Err("Nothing answered at that address. Check the port, and that it's running".into()));
        bad.extend(s.report("settings", true));
        let mut s = Window::demo(w, h);
        let wide = w > 1400.0;
        let list = s.report("list", true);
        if wide {
            bad.extend(list); // the small window scrolls sideways
        }
        s.app.error = "Sonarr: The token or API key was refused. Its titles can't be deleted until this is fixed.".into();
        s.app.settings.view = View::Posters;
        bad.extend(s.report("posters", true));
        s.app.error.clear();
        s.app.selected = ["0", "5", "11"].map(String::from).into();
        s.app.ask();
        bad.extend(s.report("warning", false).into_iter().filter(|_| wide));
        let row = |k: &str, t: &str, r| (k.to_string(), t.to_string(), 1 << 36, "Radarr", r);
        s.app.asking = None;
        s.app.deleting = Some(Deleting {
            list: vec![row("a", "One", Some(Ok(()))), row("b", "Two", Some(Err("Nothing answered at that address. Check the port, and that it's running".into()))), row("c", "Under the Ice Shelf and Other Very Long Documentary Titles That Go On", None), row("d", "Four", None)],
            over: false,
            stop: Default::default(),
        });
        bad.extend(s.report("progress", false).into_iter().filter(|_| wide));
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

#[test]
fn click_through() {
    let mut s = Window::demo(1440.0, 900.0);
    assert!(s.has("10 titles never watched") && !s.has("Night Desk"));
    s.click("Watched");
    assert!(s.has("4 titles watched") && s.has("6 Dec 2026"), "dates show in the Watched tab");
    s.click("Everything");
    s.menu("Anime");
    assert!(s.has("3 titles, using"));
    s.menu("All libraries");
    s.click("Never watched");
    s.click("Channels");
    assert_eq!(s.app.data.items[s.app.rows[0]].channels, "7.1");
    s.click("Channels");
    assert_eq!(s.app.data.items[s.app.rows[0]].channels, "Mixed");

    // Ticking
    s.tick("The Salt Road");
    s.tick("The Last Signal Box");
    assert_eq!(s.app.selected.len(), 2, "everything can be ticked");
    assert!(s.has("ticked, 65.4 GB") && s.has("1 can't be deleted from here: Not in Radarr") && s.has("Delete 1 title"));
    // Linking: this one has no folder, so it's refused and says why
    s.click("Link 1 title");
    for _ in 0..50 {
        if s.app.linking.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        s.step(vec![]);
    }
    assert!(s.has("Couldn't link The Last Signal Box: It doesn't have a folder of its own"));
    s.click("Dismiss");
    s.click("Link");
    assert!(s.has("Couldn't link") || !s.app.linking.is_empty());
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(20));
        s.step(vec![]);
    }
    s.click("Dismiss");
    s.click("Clear ticks");
    assert!(s.has("Delete titles") && !s.has("ticked, "));
    s.click("Delete titles");
    assert!(s.app.asking.is_none());
    s.tick("The Salt Road");
    s.menu("Anime");
    assert!(s.app.selected.is_empty(), "changing library clears the ticks");
    s.menu("All libraries");

    // Deleting: nothing happens without confirming
    s.tick("The Salt Road");
    s.tick("Copper Valley");
    s.click("Delete 2 titles");
    assert!(s.has("Delete 2 titles and free 200.7 GB?") && s.has("Whole series. Last watched: Never"));
    s.click("Cancel");
    assert!(s.app.asking.is_none() && s.app.deleting.is_none() && s.app.data.items.len() == 14);
    s.click("Delete 2 titles");
    s.click("Delete 2 titles");
    for _ in 0..200 {
        if s.app.deleting.as_ref().is_some_and(|d| d.over) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        s.step(vec![]);
    }
    // There are no servers here, so both fail, stay in the list and say why.
    assert!(s.has("0 titles deleted") && s.has("2 titles not deleted") && s.has("Failed") && s.app.data.items.len() == 14);
    s.click("Done");
    assert!(s.app.deleting.is_none());
    s.click("Clear ticks");

    // Column filter
    let at = s.see().iter().rev().find(|x| x.text == "Video").unwrap().rect.center();
    s.press(at, PointerButton::Secondary);
    assert!(s.has("Show all"));
    s.report("filter", false);
    s.tick("The Salt Road"); // closes the filter, as it's a click somewhere else
    assert!(!s.has("Show all"));
    s.press(at, PointerButton::Secondary);
    s.click("HEVC");
    assert!(s.has("Show all") && s.has("5 titles never watched") && s.app.filtered(Col::Video));
    assert!(s.app.selected.is_empty(), "hidden titles don't stay ticked");
    s.click("Show all");
    assert!(s.has("10 titles never watched") && !s.app.filtered(Col::Video));
    s.click("Show all");
    assert!(s.has("0 titles never watched"));
    s.click_at(pos2(700.0, 800.0));
    s.click("Clear column filters");
    assert!(s.has("10 titles never watched"));

    // Settings
    s.size.y = 1500.0;
    s.menu("Settings");
    assert!(s.has("HD-1080p") && s.has("Monitor films when linked"));
    s.click("Monitor films when linked (Radarr may then download upgrades)");
    assert!(s.app.settings.radarr_monitor && s.has("All libraries (1)"));
    s.click("All libraries (1)");
    s.click("Documentaries (1)");
    s.click("Link 1 title");
    assert!(s.has("Link 1 title in Documentaries?") && s.has("1 title to Radarr: HD-1080p, monitored"));
    s.click("Cancel");
    assert!(s.app.linking.is_empty() && s.app.linked == (0, 1));
    s.click("Link 1 title");
    s.click("Link 1 title");
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(20));
        s.step(vec![]);
    }
    assert!(s.has("0 titles linked, 1 couldn't be"));
    s.click("Dismiss");
    s.click("Light");
    assert!(!s.app.pal.dark);
    s.click("Purple");
    assert_eq!(s.app.settings.accent, 3);
    s.click("Posters");
    s.click("Turn on logs");
    assert!(log::enabled() && log::file().exists());
    s.click("Turn on logs");
    assert!(!log::enabled());
    let saved = Settings::load();
    assert!(saved.accent == 3 && saved.view == View::Posters && saved.mode == Mode::Light && !saved.logs);
    s.click("Save connections");
    assert!(s.has("Saved"));
    s.menu("All libraries");
    assert!(s.has("Never watched") && !s.has("Managed by"));
}

/// A list long enough to scroll, like a real server's.
#[test]
fn ticks_in_a_long_list() {
    let mut s = Window::demo(1440.0, 900.0);
    let one = s.app.data.items[0].clone();
    for n in 0..3000 {
        s.app.data.items.push(Item { key: format!("x{n}"), title: format!("Film {n}"), size: one.size * 10 + n, ..one.clone() });
    }
    s.app.dirty = true;
    assert!(s.has("3010 titles"));
    s.tick("Film 2999");
    s.tick("Film 2990");
    assert_eq!(s.app.selected.len(), 2);
    s.step(vec![Event::PointerMoved(pos2(700.0, 500.0))]);
    s.step(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -5000.0), modifiers: Default::default() }]);
    for _ in 0..30 {
        s.step(vec![]);
    }
    assert!(!s.has("Film 2999") && s.has("ticked, "), "the count stays put while scrolling");
    let t = s.see().iter().filter(|t| t.text.starts_with("Film ") && t.rect.top() > 300.0).map(|t| t.text.clone()).next().unwrap();
    s.tick(&t);
    assert_eq!(s.app.selected.len(), 3);
    s.app.settings.view = View::Posters;
    let t = s.see().iter().filter(|t| t.text.starts_with("Film ") && t.clip.contains_rect(t.rect)).map(|t| t.rect.center()).next().unwrap();
    s.click_at(t);
    assert_ne!(s.app.selected.len(), 3);
}
