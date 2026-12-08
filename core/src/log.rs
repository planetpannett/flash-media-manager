//! The log file. Off unless it's switched on in Settings.
//! Tokens and API keys are never written to it.

use crate::util;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static ON: AtomicBool = AtomicBool::new(false);
static LOCK: Mutex<()> = Mutex::new(());
const MAX: u64 = 2 * 1024 * 1024;

pub fn dir() -> PathBuf {
    util::data_dir().join("logs")
}

pub fn file() -> PathBuf {
    dir().join("FlashMediaManager.log")
}

pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn write(line: &str) {
    if !enabled() {
        return;
    }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::create_dir_all(dir());
    let f = file();
    if std::fs::metadata(&f).map(|m| m.len() > MAX).unwrap_or(false) {
        let old = dir().join("FlashMediaManager.old.log");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(&f, old);
    }
    if let Ok(mut h) = std::fs::OpenOptions::new().create(true).append(true).open(&f) {
        let t = util::now();
        let (y, m, d) = util::civil(t);
        let s = t.rem_euclid(86400);
        let line = line.replace(['\r', '\n'], " ");
        let _ = writeln!(h, "{y}-{m:02}-{d:02} {:02}:{:02}:{:02}Z  {line}", s / 3600, s / 60 % 60, s % 60);
    }
}
