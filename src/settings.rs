//! Settings, kept in %APPDATA%\FlashMediaManager\settings.txt

use crate::platform;
use fmm_core::api::{Server, Servers};
use fmm_core::util::data_dir;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Auto,
    Dark,
    Light,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    List,
    Compact,
    Posters,
}

#[derive(Clone, PartialEq)]
pub struct Settings {
    pub mode: Mode,
    pub view: View,
    pub accent: usize,
    pub servers: Servers,
    pub check_updates: bool,
    pub logs: bool,
    /// Used when a title is linked. Quality 0 picks a 1080p profile.
    pub radarr_quality: i64,
    pub radarr_monitor: bool,
    pub sonarr_quality: i64,
    pub sonarr_monitor: bool,
    /// The anime library's key, "none", or empty to go by its name.
    pub anime: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Auto,
            view: View::List,
            accent: 0,
            servers: Servers::default(),
            check_updates: true,
            logs: false,
            radarr_quality: 0,
            radarr_monitor: false,
            sonarr_quality: 0,
            sonarr_monitor: false,
            anime: String::new(),
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(data_dir().join("settings.txt")).unwrap_or_default();
        Self::read(&text)
    }

    fn read(text: &str) -> Self {
        let m: HashMap<&str, &str> = text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim())).collect();
        let get = |k: &str| m.get(k).copied().unwrap_or("");
        let server = |n: &str| Server {
            url: get(&format!("{n}_url")).to_string(),
            key: platform::unprotect(get(&format!("{n}_key"))).unwrap_or_default(),
        };
        Self {
            mode: match get("mode") {
                "dark" => Mode::Dark,
                "light" => Mode::Light,
                _ => Mode::Auto,
            },
            view: match get("view") {
                "compact" => View::Compact,
                "posters" => View::Posters,
                _ => View::List,
            },
            accent: get("accent").parse().unwrap_or(0),
            servers: Servers { plex: server("plex"), tautulli: server("tautulli"), sonarr: server("sonarr"), radarr: server("radarr") },
            check_updates: get("check_updates") != "0",
            logs: get("logs") == "1",
            radarr_quality: get("radarr_quality").parse().unwrap_or(0),
            radarr_monitor: get("radarr_monitor") == "1",
            sonarr_quality: get("sonarr_quality").parse().unwrap_or(0),
            sonarr_monitor: get("sonarr_monitor") == "1",
            anime: get("anime").to_string(),
        }
    }

    fn write(&self) -> Result<String, String> {
        let mode = ["auto", "dark", "light"][self.mode as usize];
        let view = ["list", "compact", "posters"][self.view as usize];
        let mut t = format!(
            "mode={mode}\nview={view}\naccent={}\ncheck_updates={}\nlogs={}\n",
            self.accent, self.check_updates as u8, self.logs as u8
        );
        t.push_str(&format!(
            "radarr_quality={}\nradarr_monitor={}\nsonarr_quality={}\nsonarr_monitor={}\nanime={}\n",
            self.radarr_quality, self.radarr_monitor as u8, self.sonarr_quality, self.sonarr_monitor as u8, self.anime
        ));
        let s = &self.servers;
        for (n, v) in [("plex", &s.plex), ("tautulli", &s.tautulli), ("sonarr", &s.sonarr), ("radarr", &s.radarr)] {
            let key = platform::protect(v.key.trim()).ok_or("Windows couldn't protect the keys")?;
            t.push_str(&format!("{n}_url={}\n{n}_key={key}\n", v.url.trim()));
        }
        Ok(t)
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = data_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        // Write a new file, then swap it in, so a crash can't leave half a file.
        let tmp = dir.join("settings.new");
        std::fs::write(&tmp, self.write()?).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, dir.join("settings.txt")).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let mut s = Settings { mode: Mode::Light, view: View::Posters, accent: 3, check_updates: false, logs: true, radarr_quality: 4, sonarr_monitor: true, anime: "2".into(), ..Default::default() };
        s.servers.plex = Server { url: "https://plex.example/?a=b".into(), key: "tok=en".into() };
        assert!(Settings::read(&s.write().unwrap()) == s);
        assert!(Settings::read("") == Settings::default());
    }
}
