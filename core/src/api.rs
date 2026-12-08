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
            Ok(list) => link(&mut data.items, kind, &list),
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
