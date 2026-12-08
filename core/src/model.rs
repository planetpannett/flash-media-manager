//! What the app shows, and the rules for matching titles between services.

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Movie,
    Show,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Manager {
    Radarr,
    Sonarr,
}

impl Manager {
    pub fn name(self) -> &'static str {
        match self {
            Manager::Radarr => "Radarr",
            Manager::Sonarr => "Sonarr",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Library {
    pub key: String,
    pub title: String,
    pub kind: Kind,
}

/// A title's IDs on the film and TV databases.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ids {
    pub tmdb: i64,
    pub tvdb: i64,
    pub imdb: String,
}

/// The matching entry in Sonarr or Radarr.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub manager: Manager,
    pub id: i64,
    /// TMDB ID for films, TVDB ID for shows. Checked again before deleting.
    pub check_id: i64,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub key: String,
    pub lib: usize,
    pub kind: Kind,
    pub title: String,
    pub year: i64,
    pub added: i64,
    pub thumb: String,
    pub size: u64,
    pub video: String,
    pub audio: String,
    pub channels: String,
    pub plays: u64,
    pub last: i64,
    pub ids: Ids,
    /// Where Plex finds the files (one per folder is enough).
    pub files: Vec<String>,
    pub link: Option<Link>,
    /// Why there's no link, in words.
    pub why: String,
    /// It could be added to Sonarr or Radarr.
    pub can_link: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Data {
    pub libraries: Vec<Library>,
    pub items: Vec<Item>,
    /// When Tautulli's history begins. 0 if it's empty.
    pub since: i64,
    /// Quality profiles (ID and name) in Radarr and Sonarr.
    pub radarr_profiles: Vec<(i64, String)>,
    pub sonarr_profiles: Vec<(i64, String)>,
    /// Things that went wrong but didn't stop the load.
    pub notes: Vec<String>,
}

/// An entry in Sonarr or Radarr.
#[derive(Clone, Debug)]
pub struct ArrItem {
    pub id: i64,
    pub ids: Ids,
    pub path: String,
    pub size: u64,
    /// The film's file name in Radarr.
    pub file: String,
}

/// Titles compared without case, spaces or punctuation.
pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(|c| c.to_lowercase()).collect()
}

/// Read an ID from a Plex guid, new style or from the old agents.
pub fn read_guid(g: &str, ids: &mut Ids) {
    let Some((scheme, rest)) = g.split_once("://") else { return };
    let rest = rest.split(['?', '/']).next().unwrap_or("");
    let num = || rest.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0);
    match scheme {
        "tmdb" | "com.plexapp.agents.themoviedb" => ids.tmdb = num(),
        "tvdb" | "com.plexapp.agents.thetvdb" => ids.tvdb = num(),
        "imdb" | "com.plexapp.agents.imdb" if rest.starts_with("tt") => ids.imdb = rest.to_string(),
        "com.plexapp.agents.hama" => {
            if let Some(n) = rest.strip_prefix("tvdb-") {
                ids.tvdb = n.parse().unwrap_or(0);
            }
        }
        _ => {}
    }
}

pub(crate) fn parts(p: &str) -> Vec<String> {
    // Compared without punctuation: Windows drops the last dot of "S.W.A.T.", for one.
    p.split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .map(|s| match norm(s) {
            n if n.is_empty() => s.to_lowercase(),
            n => n,
        })
        .collect()
}

/// How well a Sonarr/Radarr entry matches the files in Plex.
/// 2: the file is inside that folder. 1: same folder name, file name or exact
/// size, on a different drive or share (as when one of them runs in Docker).
/// 0: a different copy.
fn same_files(a: &ArrItem, it: &Item) -> u8 {
    let dir = parts(&a.path);
    let name = parts(&a.file).pop().unwrap_or_default();
    let mut best = u8::from(a.size > 0 && a.size == it.size);
    for f in &it.files {
        let f = parts(f);
        let Some((file, dirs)) = f.split_last() else { continue };
        if !dir.is_empty() && dirs.starts_with(&dir) {
            return 2;
        }
        if dir.last().is_some_and(|l| dirs.contains(l)) || (!name.is_empty() && *file == name) {
            best = 1;
        }
    }
    best
}

/// Link each title to its Sonarr or Radarr entry, by ID and never by name.
/// The folder has to match too, so a second copy (say a 4K library) can't be
/// mistaken for the one Radarr looks after.
pub fn link(items: &mut [Item], kind: Kind, arr: &[ArrItem]) {
    let manager = if kind == Kind::Movie { Manager::Radarr } else { Manager::Sonarr };
    let main = |i: &Ids| if kind == Kind::Movie { i.tmdb } else { i.tvdb };
    let mut by_main: HashMap<i64, &ArrItem> = HashMap::new();
    let mut by_imdb: HashMap<&str, &ArrItem> = HashMap::new();
    for a in arr.iter().filter(|a| main(&a.ids) > 0) {
        by_main.insert(main(&a.ids), a);
        if !a.ids.imdb.is_empty() {
            by_imdb.insert(&a.ids.imdb, a);
        }
    }
    let mut claims: HashMap<i64, Vec<(usize, u8)>> = HashMap::new();
    for (n, it) in items.iter_mut().enumerate().filter(|(_, i)| i.kind == kind) {
        it.link = None;
        it.why = String::new();
        it.can_link = false;
        let m = main(&it.ids);
        if m == 0 && it.ids.imdb.is_empty() {
            it.why = format!("Plex has no {} ID for it", if kind == Kind::Movie { "TMDB" } else { "TVDB" });
            continue;
        }
        let found = if m > 0 { by_main.get(&m) } else { by_imdb.get(it.ids.imdb.as_str()) };
        let Some(a) = found else {
            it.why = format!("Not in {}", manager.name());
            it.can_link = kind == Kind::Movie || m > 0;
            continue;
        };
        let q = same_files(a, it);
        if q == 0 {
            it.why = format!("{} has it in a different folder, {}", manager.name(), a.path);
            continue;
        }
        it.link = Some(Link { manager, id: a.id, check_id: main(&a.ids), size: a.size });
        claims.entry(a.id).or_default().push((n, q));
    }
    // Several Plex titles for one entry (a 4K copy, or two editions in one
    // folder): deleting could take the wrong one too, so only keep a link when
    // exactly one of them is certain.
    for c in claims.values().filter(|c| c.len() > 1) {
        let certain = c.iter().filter(|(_, q)| *q == 2).count();
        for &(n, q) in c {
            if q < 2 || certain != 1 {
                items[n].link = None;
                items[n].why = format!("Plex has more than one copy for the same {} entry", manager.name());
            }
        }
    }
}

/// "season01", "s02", "specials" and the like.
fn is_season(d: &str) -> bool {
    let number = |p: &str| d.strip_prefix(p).is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()));
    matches!(d, "specials" | "special" | "extras") || ["season", "series", "staffel", "saison", "s"].iter().any(|p| number(p))
}

/// The folder that belongs to one title and nothing else, for each title asked
/// for. Sonarr and Radarr delete a title's whole folder, so a shared one must
/// never be linked.
pub fn own_folders(items: &[Item], wanted: &[usize]) -> Vec<Result<Vec<String>, String>> {
    // Who has files in or under each folder: one title, or None for several.
    let mut users: HashMap<String, Option<usize>> = HashMap::new();
    for (n, i) in items.iter().enumerate() {
        for f in &i.files {
            let mut dir = parts(f);
            dir.pop();
            while !dir.is_empty() {
                users.entry(dir.join("/")).and_modify(|u| *u = u.filter(|k| *k == n)).or_insert(Some(n));
                dir.pop();
            }
        }
    }
    let one = |n: usize| {
        let it = &items[n];
        let mut found: Option<Vec<String>> = None;
        for f in &it.files {
            let mut dir = parts(f);
            dir.pop();
            if it.kind == Kind::Show && dir.last().is_some_and(|d| is_season(d)) {
                dir.pop();
            }
            match &found {
                Some(d) if *d != dir => return Err("Its files are in more than one folder".to_string()),
                _ => found = Some(dir),
            }
        }
        let dir = found.filter(|d| d.len() > 1).ok_or("It doesn't have a folder of its own")?;
        if users.get(&dir.join("/")) != Some(&Some(n)) {
            return Err("It shares its folder with other titles, so it needs a folder of its own first".into());
        }
        Ok(dir)
    };
    wanted.iter().map(|&n| one(n)).collect()
}

pub fn own_folder(items: &[Item], n: usize) -> Result<Vec<String>, String> {
    own_folders(items, &[n]).remove(0)
}

/// One play from Tautulli's history.
#[derive(Clone, Debug, Default)]
pub struct Play {
    pub kind: Option<Kind>,
    /// The film's key, or the show's key for an episode.
    pub key: String,
    pub title: String,
    pub year: i64,
    pub date: i64,
}

/// Count plays for each title. Matches on Plex's key first. Plex gives a title
/// a new key when its files are replaced or re-added, so name is checked too.
/// A wrong match here only ever makes something look watched, never unwatched.
pub fn apply_plays(items: &mut [Item], plays: &[Play]) {
    type Id = (bool, String, i64);
    // Plays are numbered so one play can't be counted twice for a title.
    let mut by_key: HashMap<(bool, &str), Vec<usize>> = HashMap::new();
    let mut by_name: HashMap<Id, Vec<usize>> = HashMap::new();
    for (n, p) in plays.iter().enumerate() {
        let Some(k) = p.kind else { continue };
        let movie = k == Kind::Movie;
        if !p.key.is_empty() {
            by_key.entry((movie, &p.key)).or_default().push(n);
        }
        let t = norm(&p.title);
        if !t.is_empty() {
            // An episode's year isn't the show's year, so shows match on name alone.
            by_name.entry((movie, t, if movie { p.year } else { 0 })).or_default().push(n);
        }
    }
    for it in items.iter_mut() {
        let movie = it.kind == Kind::Movie;
        let mut hits: Vec<usize> = by_key.get(&(movie, it.key.as_str())).cloned().unwrap_or_default();
        let mut names = vec![norm(&it.title)];
        if !movie {
            // "The Office (US)" in one place can be "The Office" in the other.
            let bare = norm(it.title.split(" (").next().unwrap_or(""));
            if bare != names[0] {
                names.push(bare);
            }
        }
        for t in names.into_iter().filter(|t| !t.is_empty()) {
            if let Some(v) = by_name.get(&(movie, t, if movie { it.year } else { 0 })) {
                hits.extend(v);
            }
        }
        hits.sort_unstable();
        hits.dedup();
        it.plays = it.plays.max(hits.len() as u64);
        for h in hits {
            it.last = it.last.max(plays[h].date);
        }
    }
}

pub fn video_name(c: &str) -> String {
    match c.to_ascii_lowercase().as_str() {
        "" => String::new(),
        "hevc" | "h265" => "HEVC".into(),
        "h264" | "avc" => "H.264".into(),
        "mpeg2video" => "MPEG-2".into(),
        "mpeg4" => "MPEG-4".into(),
        "vc1" => "VC-1".into(),
        "msmpeg4v3" | "msmpeg4v2" => "DivX".into(),
        o => o.to_ascii_uppercase(),
    }
}

pub fn audio_name(c: &str) -> String {
    match c.to_ascii_lowercase().as_str() {
        "truehd" => "TrueHD".into(),
        "dca" => "DTS".into(),
        "dca-ma" => "DTS-HD".into(),
        "opus" => "Opus".into(),
        "vorbis" => "Vorbis".into(),
        o => o.to_ascii_uppercase(),
    }
}

pub fn channel_name(n: i64) -> String {
    match n {
        0 => String::new(),
        1 => "Mono".into(),
        2 => "Stereo".into(),
        3 => "2.1".into(),
        6 => "5.1".into(),
        7 => "6.1".into(),
        8 => "7.1".into(),
        n => format!("{n} ch"),
    }
}

/// For sorting the Channels column.
pub fn channel_rank(s: &str) -> u32 {
    match s {
        "" => 0,
        "Mixed" => 1,
        "Mono" => 2,
        "Stereo" => 3,
        "2.1" => 4,
        "5.1" => 8,
        "6.1" => 9,
        "7.1" => 10,
        o => o.trim_end_matches(" ch").parse::<u32>().map(|n| n + 2).unwrap_or(0),
    }
}

/// Keep one value, or "Mixed" when a show's episodes differ.
pub fn merge(into: &mut String, v: &str) {
    if v.is_empty() || into == v {
        return;
    }
    *into = if into.is_empty() { v.to_string() } else { "Mixed".into() };
}
