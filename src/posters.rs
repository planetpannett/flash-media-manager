//! Loads posters from Plex in the background, only for titles on screen.

use eframe::egui;
use fmm_core::api::{self, Server};
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Condvar, Mutex};

const KEEP: usize = 300;

struct Entry {
    pic: Option<egui::TextureHandle>,
    used: u64,
}

type Job = (Server, String);

pub struct Posters {
    map: HashMap<String, Entry>,
    frame: u64,
    queue: Arc<(Mutex<Vec<Job>>, Condvar)>,
    rx: mpsc::Receiver<(String, Option<egui::ColorImage>)>,
}

impl Posters {
    pub fn new(ctx: &egui::Context) -> Self {
        let queue: Arc<(Mutex<Vec<Job>>, Condvar)> = Default::default();
        let (tx, rx) = mpsc::channel();
        for _ in 0..4 {
            let (queue, tx, ctx) = (queue.clone(), tx.clone(), ctx.clone());
            std::thread::spawn(move || loop {
                let (server, thumb) = {
                    let mut q = queue.0.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        match q.pop() {
                            Some(j) => break j,
                            None => q = queue.1.wait(q).unwrap_or_else(|e| e.into_inner()),
                        }
                    }
                };
                let img = api::poster(&server, &thumb).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| {
                    let i = i.thumbnail(240, 360).to_rgba8();
                    egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw())
                });
                if tx.send((thumb, img)).is_err() {
                    return;
                }
                ctx.request_repaint();
            });
        }
        Self { map: HashMap::new(), frame: 0, queue, rx }
    }

    pub fn clear(&mut self) {
        self.queue.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.map.clear();
    }

    /// Call once a frame.
    pub fn tick(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        while let Ok((thumb, img)) = self.rx.try_recv() {
            if let (Some(e), Some(i)) = (self.map.get_mut(&thumb), img) {
                e.pic = Some(ctx.load_texture(&thumb, i, Default::default()));
            }
        }
        if self.map.len() > KEEP {
            let old = self.frame.saturating_sub(120);
            self.map.retain(|_, e| e.used >= old);
        }
    }

    pub fn get(&mut self, server: &Server, thumb: &str) -> Option<egui::TextureHandle> {
        if thumb.is_empty() || !server.is_set() {
            return None;
        }
        let frame = self.frame;
        if let Some(e) = self.map.get_mut(thumb) {
            e.used = frame;
            return e.pic.clone();
        }
        self.map.insert(thumb.into(), Entry { pic: None, used: frame });
        self.queue.0.lock().unwrap_or_else(|e| e.into_inner()).push((server.clone(), thumb.into()));
        self.queue.1.notify_one();
        None
    }
}
