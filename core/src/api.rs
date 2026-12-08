//! Plex, Tautulli, Sonarr and Radarr.

use crate::http::{self, check, request};
use crate::json::Json;
use crate::log;
use crate::model::*;
use crate::util::enc;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Default, PartialEq)]
pub struct Server {
    pub url: String,
    pub key: String,
}

impl Server {
    pub fn is_set(&self) -> bool {
        !self.url.trim().is_empty() && !self.key.trim().is_empty()
    }
    fn base(&self) -> String {
        http::clean_base(&self.url)
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct Servers {
    pub plex: Server,
    pub tautulli: Server,
    pub sonarr: Server,
    pub radarr: Server,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Service {
    Plex,
    Tautulli,
    Sonarr,
    Radarr,
}

impl Service {
    pub const ALL: [Service; 4] = [Service::Plex, Service::Tautulli, Service::Sonarr, Service::Radarr];
    pub fn name(self) -> &'static str {
        ["Plex", "Tautulli", "Sonarr", "Radarr"][self as usize]
    }
}

const PAGE: usize = 1000;
const HISTORY_PAGE: usize = 5000;

fn parse(r: &http::Reply) -> Result<Json, String> {
    check(r)?;
    Json::parse(&r.text()).map_err(|_| "The answer wasn't what was expected. Check the address".to_string())
}

// ------------------------------------------------------------------ Plex

fn plex(s: &Server, path: &str, start: usize, size: usize) -> Result<Json, String> {
    let (a, b) = (start.to_string(), size.to_string());
    let r = request(
        "GET",
        &format!("{}{path}", s.base()),
        &[
            ("Accept", "application/json"),
            ("X-Plex-Token", s.key.trim()),
            ("X-Plex-Container-Start", &a),
            ("X-Plex-Container-Size", &b),
        ],
        180,
    )?;
    let j = parse(&r)?;
    match j.get("MediaContainer") {
        Json::Null => Err("That doesn't look like a Plex server".into()),
        m => Ok(m.clone()),
    }
}

pub fn plex_libraries(s: &Server) -> Result<Vec<Library>, String> {
    let c = plex(s, "/library/sections", 0, 1000)?;
    Ok(c.get("Directory")
        .arr()
        .iter()
        .filter_map(|d| {
            let kind = match d.get("type").text().as_str() {
                "movie" => Kind::Movie,
                "show" => Kind::Show,
                _ => return None, // music and photos
            };
            Some(Library { key: d.get("key").text(), title: d.get("title").text(), kind })
        })
        .collect())
}

/// Every entry of one type in a library, a page at a time.
fn plex_all(s: &Server, lib: &str, kind: u8, mut each: impl FnMut(&Json)) -> Result<(), String> {
    let mut start = 0;
    loop {
        let c = plex(s, &format!("/library/sections/{}/all?type={kind}&includeGuids=1", enc(lib)), start, PAGE)?;
        let m = c.get("Metadata").arr();
        m.iter().for_each(&mut each);
        start += m.len();
        let total = c.get("totalSize").int() as usize;
        if m.is_empty() || start >= total {
            if start < total {
                return Err("Plex stopped part way through the list. Try again".into());
            }
            return Ok(());
        }
    }
}

struct Media {
    size: u64,
    video: String,
    audio: String,
    channels: String,
    files: Vec<String>,
}

fn media(m: &Json) -> Media {
    let list = m.get("Media").arr();
    let first = list.first().cloned().unwrap_or(Json::Null);
    let parts = || list.iter().flat_map(|v| v.get("Part").arr());
    Media {
        size: parts().map(|p| p.get("size").int().max(0) as u64).sum(),
        video: video_name(&first.get("videoCodec").text()),
        audio: audio_name(&first.get("audioCodec").text()),
        channels: channel_name(first.get("audioChannels").int()),
        files: parts().map(|p| p.get("file").text()).filter(|f| !f.is_empty()).collect(),
    }
}

fn plex_item(m: &Json, lib: usize, kind: Kind) -> Item {
    let mut ids = Ids::default();
    read_guid(&m.get("guid").text(), &mut ids);
    for g in m.get("Guid").arr() {
        read_guid(&g.get("id").text(), &mut ids);
    }
    let md = media(m);
    // Plex's own record only covers the account the token belongs to.
    let seen = m.get("viewCount").int().max(m.get("viewedLeafCount").int()).max(0) as u64;
    Item {
        key: m.get("ratingKey").text(),
        lib,
        kind,
        title: m.get("title").text(),
        year: m.get("year").int(),
        added: m.get("addedAt").int(),
        thumb: m.get("thumb").text(),
        size: md.size,
        video: md.video,
        audio: md.audio,
        channels: md.channels,
        plays: seen,
        last: if seen > 0 { m.get("lastViewedAt").int() } else { 0 },
        ids,
        files: md.files,
        link: None,
        why: String::new(),
        can_link: false,
    }
}

fn plex_items(s: &Server, n: usize, lib: &Library) -> Result<Vec<Item>, String> {
    let mut items = Vec::new();
    if lib.kind == Kind::Movie {
        plex_all(s, &lib.key, 1, |m| items.push(plex_item(m, n, Kind::Movie)))?;
        return Ok(items);
    }
    plex_all(s, &lib.key, 2, |m| items.push(plex_item(m, n, Kind::Show)))?;
    let at: HashMap<String, usize> = items.iter().enumerate().map(|(i, x)| (x.key.clone(), i)).collect();
    let mut folders: HashSet<(usize, String)> = HashSet::new();
    plex_all(s, &lib.key, 4, |e| {
        let Some(&i) = at.get(&e.get("grandparentRatingKey").text()) else { return };
        let md = media(e);
        let it = &mut items[i];
        it.size += md.size;
        merge(&mut it.video, &md.video);
        merge(&mut it.audio, &md.audio);
        merge(&mut it.channels, &md.channels);
        if e.get("viewCount").int() > 0 {
            it.last = it.last.max(e.get("lastViewedAt").int());
        }
        for f in md.files {
            let dir = f.rfind(['/', '\\']).map(|p| f[..p].to_string()).unwrap_or_default();
            if folders.insert((i, dir)) {
                it.files.push(f);
            }
        }
    })?;
    Ok(items)
}

/// A small poster picture.
pub fn poster(s: &Server, thumb: &str) -> Result<Vec<u8>, String> {
    let url = format!("{}/photo/:/transcode?width=240&height=360&minSize=1&upscale=1&url={}", s.base(), enc(thumb));
    let r = request("GET", &url, &[("X-Plex-Token", s.key.trim())], 30)?;
    check(&r)?;
    Ok(r.body)
}

/// Ask Plex to look for changes, so deleted titles disappear from it.
pub fn plex_rescan(s: &Server, lib: &str) -> Result<(), String> {
    let url = format!("{}/library/sections/{}/refresh", s.base(), enc(lib));
    check(&request("GET", &url, &[("X-Plex-Token", s.key.trim())], 30)?)
}

// -------------------------------------------------------------- Tautulli

fn tautulli(s: &Server, cmd: &str) -> Result<Json, String> {
    let url = format!("{}/api/v2?cmd={cmd}", s.base());
    let get = |url: &str| -> Result<Json, String> {
        let r = request("GET", url, &[("X-Api-Key", s.key.trim())], 180)?;
        // Tautulli explains its errors in the answer, so read that first.
        match Json::parse(&r.text()) {
            Ok(j) if j.get("response") != &Json::Null => Ok(j.get("response").clone()),
            _ => {
                check(&r)?;
                Err("That doesn't look like Tautulli. Check the address".into())
            }
        }
    };
    let mut j = get(&url)?;
    if j.get("result").text() != "success" && j.get("message").text().contains("is required") {
        // Before 2.18 the key had to be in the address.
        j = get(&format!("{url}&apikey={}", enc(s.key.trim())))?;
    }
    if j.get("result").text() == "success" {
        return Ok(j.get("data").clone());
    }
    let m = j.get("message").text();
    Err(if m.to_lowercase().contains("apikey") {
        "The API key was refused".into()
    } else if m.is_empty() {
        "Tautulli reported an error".into()
    } else {
        format!("Tautulli says: {m}")
    })
}

/// Tautulli sends "&" in titles as "&amp;".
fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

/// Tautulli's whole history, including archived users and anything playing now.
/// Returns the plays and the date of the first one.
pub fn history(s: &Server) -> Result<(Vec<Play>, i64), String> {
    let mut plays = Vec::new();
    let (mut start, mut since) = (0usize, 0i64);
    loop {
        let d = tautulli(
            s,
            &format!("get_history&grouping=1&include_activity=1&include_archived=1&order_column=date&order_dir=asc&start={start}&length={HISTORY_PAGE}"),
        )?;
        let rows = d.get("data");
        if !rows.is_arr() {
            return Err("Tautulli didn't send its history".into());
        }
        let rows = rows.arr();
        for r in rows {
            let date = r.get("date").int();
            if date > 0 && (since == 0 || date < since) {
                since = date;
            }
            if r.get("live").int() == 1 {
                continue;
            }
            let (kind, key, title) = match r.get("media_type").text().as_str() {
                "movie" => (Kind::Movie, "rating_key", "title"),
                "episode" => (Kind::Show, "grandparent_rating_key", "grandparent_title"),
                _ => continue,
            };
            plays.push(Play {
                kind: Some(kind),
                key: r.get(key).text(),
                title: unescape(&r.get(title).text()),
                year: r.get("year").int(),
                date,
            });
        }
        start += rows.len();
        let total = d.get("recordsFiltered").int() as usize;
        if rows.is_empty() || start >= total {
            if start < total {
                return Err("Tautulli stopped part way through its history. Try again".into());
            }
            return Ok((plays, since));
        }
    }
}

// ------------------------------------------------------ Sonarr and Radarr

fn arr(s: &Server, method: &str, path: &str) -> Result<http::Reply, String> {
    request(method, &format!("{}/api/v3/{path}", s.base()), &[("X-Api-Key", s.key.trim())], 180)
}

fn arr_item(j: &Json) -> ArrItem {
    ArrItem {
        id: j.get("id").int(),
        ids: Ids { tmdb: j.get("tmdbId").int(), tvdb: j.get("tvdbId").int(), imdb: j.get("imdbId").text() },
        path: j.get("path").text(),
        file: j.get("movieFile").get("relativePath").text(),
        size: j.get("sizeOnDisk").int().max(j.get("statistics").get("sizeOnDisk").int()).max(0) as u64,
    }
}

fn arr_list(s: &Server, m: Manager) -> Result<Vec<ArrItem>, String> {
    // Make sure it's the right program before trusting its IDs.
    arr_test(s, m)?;
    let j = parse(&arr(s, "GET", noun(m))?)?;
    if !j.is_arr() {
        return Err(format!("{} didn't send its list", m.name()));
    }
    Ok(j.arr().iter().map(arr_item).filter(|a| a.id > 0).collect())
}

fn noun(m: Manager) -> &'static str {
    match m {
        Manager::Radarr => "movie",
        Manager::Sonarr => "series",
    }
}

fn arr_test(s: &Server, m: Manager) -> Result<String, String> {
    let j = parse(&arr(s, "GET", "system/status")?)?;
    let app = j.get("appName").text();
    if !app.eq_ignore_ascii_case(m.name()) {
        return Err(if app.is_empty() {
            format!("That doesn't look like {}", m.name())
        } else {
            format!("That's {app}, not {}", m.name())
        });
    }
    Ok(j.get("version").text())
}

/// Remove a title from Sonarr or Radarr and delete its files.
pub fn delete(servers: &Servers, l: &Link, block: bool) -> Result<(), String> {
    let s = match l.manager {
        Manager::Radarr => &servers.radarr,
        Manager::Sonarr => &servers.sonarr,
    };
    // Check that the entry is still the same title before touching anything.
    arr_test(s, l.manager)?;
    let now = arr_item(&parse(&arr(s, "GET", &format!("{}/{}", noun(l.manager), l.id))?)?);
    let same = match l.manager {
        Manager::Radarr => now.ids.tmdb,
        Manager::Sonarr => now.ids.tvdb,
    };
    if l.check_id <= 0 || same != l.check_id || now.id != l.id {
        return Err(format!("{} has changed since the list was loaded. Refresh and try again", l.manager.name()));
    }
    let exclude = match l.manager {
        Manager::Radarr => "addImportExclusion",
        Manager::Sonarr => "addImportListExclusion",
    };
    check(&arr(s, "DELETE", &format!("{}/{}?deleteFiles=true&{exclude}={block}", noun(l.manager), l.id))?)
}

// --------------------------------------------------------------- Linking

/// Quality profiles: ID and name.
fn profiles(s: &Server) -> Result<Vec<(i64, String)>, String> {
    let j = parse(&arr(s, "GET", "qualityprofile")?)?;
    Ok(j.arr().iter().map(|p| (p.get("id").int(), p.get("name").text())).filter(|p| p.0 > 0).collect())
}

/// The chosen profile, or the first 1080p one, or the first.
pub fn pick_profile(list: &[(i64, String)], chosen: i64) -> Option<&(i64, String)> {
    list.iter().find(|p| p.0 == chosen).or_else(|| list.iter().find(|p| p.1.contains("1080"))).or(list.first())
}

/// Adds titles that are already on the server to Sonarr or Radarr.
pub struct Linker {
    server: Server,
    manager: Manager,
    profile: i64,
    monitored: bool,
    /// Sonarr 3 needs one of these too.
    language: i64,
    /// Folders inside the root folders that nothing is using yet.
    free: Vec<String>,
}

impl Linker {
    pub fn new(servers: &Servers, manager: Manager, chosen: i64, monitored: bool) -> Result<Self, String> {
        let server = match manager {
            Manager::Radarr => servers.radarr.clone(),
            Manager::Sonarr => servers.sonarr.clone(),
        };
        let version = arr_test(&server, manager)?;
        let list = profiles(&server)?;
        let profile = pick_profile(&list, chosen).ok_or("There are no quality profiles")?.0;
        let language = if manager == Manager::Sonarr && version.starts_with("3.") {
            parse(&arr(&server, "GET", "languageprofile")?)?.arr().first().map_or(1, |l| l.get("id").int())
        } else {
            0
        };
        let roots = parse(&arr(&server, "GET", "rootfolder")?)?;
        let free = roots.arr().iter().flat_map(|r| r.get("unmappedFolders").arr()).map(|u| u.get("path").text()).filter(|p| !p.is_empty()).collect();
        Ok(Self { server, manager, profile, monitored, language, free })
    }

    /// `folder` comes from `own_folder`.
    pub fn add(&mut self, it: &Item, folder: &[String], anime: bool) -> Result<Link, String> {
        let name = self.manager.name();
        // Find the same folder as Sonarr or Radarr sees it: the same path, or
        // else the only free folder with that name. Two Windows paths have to be
        // the same, or a second copy on another drive could be linked instead.
        let drive = |p: &str| p.as_bytes().get(1) == Some(&b':');
        let local = it.files.iter().any(|f| drive(f));
        let same: Vec<usize> = (0..self.free.len()).filter(|&n| parts(&self.free[n]) == folder).collect();
        let named: Vec<usize> = (0..self.free.len()).filter(|&n| parts(&self.free[n]).last() == folder.last() && !(local && drive(&self.free[n]))).collect();
        let at = match (same.as_slice(), named.as_slice()) {
            ([n], _) | ([], [n]) => *n,
            ([], []) => return Err(format!("{name} can't see its folder. Check that it's inside one of {name}'s root folders")),
            _ => return Err(format!("{name} has more than one folder with that name")),
        };
        let path = self.free[at].clone();

        let found = match self.manager {
            Manager::Radarr if it.ids.tmdb > 0 => parse(&arr(&self.server, "GET", &format!("movie/lookup/tmdb?tmdbId={}", it.ids.tmdb))?)?,
            Manager::Radarr => parse(&arr(&self.server, "GET", &format!("movie/lookup/imdb?imdbId={}", enc(&it.ids.imdb)))?)?,
            Manager::Sonarr => {
                let j = parse(&arr(&self.server, "GET", &format!("series/lookup?term=tvdb%3A{}", it.ids.tvdb))?)?;
                j.arr().iter().find(|s| s.get("tvdbId").int() == it.ids.tvdb).cloned().unwrap_or(Json::Null)
            }
        };
        let (check_id, right) = match self.manager {
            Manager::Radarr if it.ids.tmdb > 0 => (found.get("tmdbId").int(), found.get("tmdbId").int() == it.ids.tmdb),
            Manager::Radarr => (found.get("tmdbId").int(), !it.ids.imdb.is_empty() && found.get("imdbId").text() == it.ids.imdb),
            Manager::Sonarr => (found.get("tvdbId").int(), it.ids.tvdb > 0),
        };
        if check_id <= 0 || !right {
            return Err(format!("{name} couldn't find it online"));
        }
        if found.get("id").int() > 0 {
            return Err(format!("It's already in {name}. Refresh to see it"));
        }

        let mut body = found;
        if let Json::Obj(m) = &mut body {
            m.remove("rootFolderPath");
            m.remove("folder");
        }
        body.set("path", Json::str(&path));
        body.set("qualityProfileId", Json::Num(self.profile as f64));
        body.set("monitored", Json::Bool(self.monitored));
        body.set("tags", Json::Arr(vec![]));
        // Never search for anything: the files are already here.
        let no = Json::Bool(false);
        match self.manager {
            Manager::Radarr => {
                body.set("minimumAvailability", Json::str("released"));
                let monitor = if self.monitored { "movieOnly" } else { "none" };
                body.set("addOptions", Json::obj(&[("monitor", Json::str(monitor)), ("searchForMovie", no)]));
            }
            Manager::Sonarr => {
                body.set("seasonFolder", Json::Bool(true));
                body.set("seriesType", Json::str(if anime { "anime" } else { "standard" }));
                if self.language > 0 {
                    body.set("languageProfileId", Json::Num(self.language as f64));
                }
                let monitor = if self.monitored { "all" } else { "none" };
                body.set(
                    "addOptions",
                    Json::obj(&[("monitor", Json::str(monitor)), ("searchForMissingEpisodes", no.clone()), ("searchForCutoffUnmetEpisodes", no)]),
                );
            }
        }
        let url = format!("{}/api/v3/{}", self.server.base(), noun(self.manager));
        let r = http::send("POST", &url, &[("X-Api-Key", self.server.key.trim())], 180, Some(&body.write()))?;
        if r.status == 400 {
            // It explains what was wrong in a list.
            let why = Json::parse(&r.text()).map(|j| j.arr().iter().map(|e| e.get("errorMessage").text()).collect::<Vec<_>>().join(". ")).unwrap_or_default();
            return Err(format!("{name} refused it. {why}"));
        }
        let new = arr_item(&parse(&r)?);
        if new.id <= 0 {
            return Err(format!("{name} didn't confirm it was added"));
        }
        self.free.remove(at);
        log::write(&format!("Linked {} to {name}, {path}", it.title));
        Ok(Link { manager: self.manager, id: new.id, check_id, size: it.size })
    }
}

// ------------------------------------------------------------- Everything

/// Try one connection. Returns a short description of what answered.
pub fn test(service: Service, s: &Server) -> Result<String, String> {
    if !s.is_set() {
        return Err("Enter the address and the token or key first".into());
    }
    let r = match service {
        Service::Plex => plex_libraries(s).map(|l| match l.len() {
            1 => "Connected, 1 library".to_string(),
            n => format!("Connected, {n} libraries"),
        }),
        Service::Tautulli => tautulli(s, "get_history&length=1").map(|_| "Connected".to_string()),
        Service::Sonarr => arr_test(s, Manager::Sonarr).map(|v| format!("Connected, version {v}")),
        Service::Radarr => arr_test(s, Manager::Radarr).map(|v| format!("Connected, version {v}")),
    };
    log::write(&format!("Test {}: {}", service.name(), r.as_ref().unwrap_or_else(|e| e)));
    r
}

/// Load every library, then work out what's been watched.
/// Without Tautulli's history this stops, rather than calling everything unwatched.
pub fn load(s: &Servers, step: &dyn Fn(String)) -> Result<Data, String> {
    let fail = |n: &str| {
        let n = n.to_string();
        move |e: String| format!("{n}: {e}")
    };
    if !s.plex.is_set() || !s.tautulli.is_set() {
        return Err("Add your Plex and Tautulli details in Settings to get started".into());
    }
    step("Reading Tautulli's history".into());
    let (plays, since) = history(&s.tautulli).map_err(fail("Tautulli"))?;
    step("Reading your Plex libraries".into());
    let mut data = Data { libraries: plex_libraries(&s.plex).map_err(fail("Plex"))?, since, ..Default::default() };
    for (n, lib) in data.libraries.iter().enumerate() {
        step(format!("Reading {}", lib.title));
        data.items.extend(plex_items(&s.plex, n, lib).map_err(fail(&format!("Plex, {}", lib.title)))?);
    }
    apply_plays(&mut data.items, &plays);
    if since == 0 {
        data.notes.push("Tautulli's history is empty, so most titles will look unwatched.".into());
    }
    for (m, kind, server) in [(Manager::Radarr, Kind::Movie, &s.radarr), (Manager::Sonarr, Kind::Show, &s.sonarr)] {
        let mut unlinked = |why: String| data.items.iter_mut().filter(|i| i.kind == kind).for_each(|i| i.why = why.clone());
        if !server.is_set() {
            unlinked(format!("{} isn't set up in Settings", m.name()));
            continue;
        }
        step(format!("Reading {}", m.name()));
        match arr_list(server, m) {
            Ok(list) => {
                link(&mut data.items, kind, &list);
                let p = profiles(server).unwrap_or_default();
                match m {
                    Manager::Radarr => data.radarr_profiles = p,
                    Manager::Sonarr => data.sonarr_profiles = p,
                }
            }
            Err(e) => {
                unlinked(format!("{} couldn't be read", m.name()));
                data.notes.push(format!("{}: {e}. Its titles can't be deleted until this is fixed.", m.name()));
            }
        }
    }
    log::write(&format!(
        "Loaded {} titles in {} libraries, {} plays, {} never watched, {} linked",
        data.items.len(),
        data.libraries.len(),
        plays.len(),
        data.items.iter().filter(|i| i.plays == 0).count(),
        data.items.iter().filter(|i| i.link.is_some()).count()
    ));
    // Say in the log why titles weren't matched.
    let mut why: HashMap<&str, usize> = HashMap::new();
    for i in data.items.iter().filter(|i| i.link.is_none()) {
        *why.entry(i.why.split(',').next().unwrap_or("")).or_default() += 1;
    }
    for (w, n) in why {
        log::write(&format!("Not linked: {n} titles. {w}"));
    }
    for i in data.items.iter().filter(|i| i.why.contains("different folder")).take(5) {
        log::write(&format!("  {}: {}. Plex: {}", i.title, i.why, i.files.first().map_or("", |f| f)));
    }
    Ok(data)
}
