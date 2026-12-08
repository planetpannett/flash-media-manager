//! Runs the real code against pretend Plex, Tautulli, Sonarr and Radarr servers.

use fmm_core::api::*;
use fmm_core::json::Json;
use fmm_core::model::{own_folder, Ids, Item, Kind, Manager};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

type Log = Arc<Mutex<Vec<String>>>;

/// Answers each request with `f(method, path, headers)`.
fn serve(f: impl Fn(&str, &str, &str) -> (u16, String) + Send + 'static) -> (String, Log) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let log: Log = Default::default();
    let seen = log.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut buf = Vec::new();
            let mut b = [0u8; 2048];
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                match s.read(&mut b) {
                    Ok(n) if n > 0 => buf.extend_from_slice(&b[..n]),
                    _ => break,
                }
            }
            // Then the body, if there is one.
            let head = String::from_utf8_lossy(&buf).to_lowercase();
            let want: usize = head.split("content-length: ").nth(1).and_then(|s| s.split('\r').next()).and_then(|s| s.parse().ok()).unwrap_or(0);
            let start = buf.windows(4).position(|w| w == b"\r\n\r\n").map_or(0, |p| p + 4);
            while buf.len() < start + want {
                match s.read(&mut b) {
                    Ok(n) if n > 0 => buf.extend_from_slice(&b[..n]),
                    _ => break,
                }
            }
            let req = String::from_utf8_lossy(&buf).into_owned();
            let mut first = req.lines().next().unwrap_or("").split(' ');
            let (m, p) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
            seen.lock().unwrap().push(format!("{m} {p}"));
            let (code, body) = f(m, p, &req);
            let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    (url, log)
}

fn srv(url: &str, key: &str) -> Server {
    Server { url: url.into(), key: key.into() }
}

fn film(key: u32, title: &str, year: u32, guid: &str, file: &str, extra: &str) -> String {
    format!(
        r#"{{"ratingKey":"{key}","title":"{title}","year":{year},"addedAt":1700000000,"thumb":"/t/{key}","Guid":[{{"id":"{guid}"}}],
        "Media":[{{"videoCodec":"hevc","audioCodec":"eac3","audioChannels":6,"Part":[{{"size":1000,"file":"{file}"}}]}}]{extra}}}"#
    )
}

fn plex_server() -> (String, Log) {
    serve(|_, p, h| {
        if !h.contains("X-Plex-Token: pt") {
            return (401, "<html>no</html>".into());
        }
        let wrap = |v: Vec<String>| {
            let start: usize = h.lines().find_map(|l| l.strip_prefix("X-Plex-Container-Start: ")).unwrap().trim().parse().unwrap();
            // Hands out two at a time, to test paging.
            let page: Vec<String> = v.iter().skip(start).take(2).cloned().collect();
            (200, format!(r#"{{"MediaContainer":{{"totalSize":{},"Metadata":[{}]}}}}"#, v.len(), page.join(",")))
        };
        let path = p.split("&includeGuids").next().unwrap();
        match path {
            "/library/sections" => (
                200,
                r#"{"MediaContainer":{"Directory":[
                {"key":"1","title":"Films","type":"movie"},{"key":"9","title":"Music","type":"artist"},
                {"key":"2","title":"Anime","type":"show"},{"key":"3","title":"4K Films","type":"movie"}]}}"#
                    .into(),
            ),
            "/library/sections/1/all?type=1" => wrap(vec![
                film(11, "Never Seen", 2020, "tmdb://501", "D:\\\\Films\\\\Never Seen (2020)\\\\a.mkv", ""),
                film(12, "Seen By Key", 2019, "tmdb://502", "D:\\\\Films\\\\Seen By Key (2019)\\\\a.mkv", ""),
                film(13, "Re-Added & Again", 2018, "tmdb://503", "D:\\\\Films\\\\Re-Added (2018)\\\\a.mkv", ""),
                film(14, "Owner Watched", 2017, "imdb://tt0000504", "D:\\\\Films\\\\Owner Watched (2017)\\\\a.mkv", r#","viewCount":2,"lastViewedAt":1710000000"#),
                film(15, "Home Video", 2016, "local://15", "D:\\\\Films\\\\Home\\\\a.mkv", ""),
                film(17, "Twin", 2005, "tmdb://507", "D:\\\\Films\\\\Twin (2005)\\\\a.mkv", ""),
                film(18, "Twin", 2005, "tmdb://507", "D:\\\\Films\\\\Twin (2005)\\\\cut.mkv", ""),
                film(19, "Swat", 2003, "tmdb://508", "D:\\\\Films\\\\Swat (2003)\\\\SWAT.1080p.mkv", ""),
                film(20, "Dots", 2004, "tmdb://509", "D:\\\\Films\\\\Dots\\\\a.mkv", ""),
                film(16, "Same Name", 2001, "tmdb://506", "D:\\\\Films\\\\Same Name (2001)\\\\a.mkv", ""),
            ]),
            "/library/sections/3/all?type=1" => {
                wrap(vec![film(31, "Never Seen", 2020, "tmdb://501", "E:\\\\4K\\\\Never Seen (2020)\\\\a.mkv", "")])
            }
            "/library/sections/2/all?type=2" => wrap(vec![
                r#"{"ratingKey":"21","title":"Show A","year":2021,"addedAt":1700000000,"Guid":[{"id":"tvdb://701"}],"leafCount":3,"viewedLeafCount":0}"#.into(),
                r#"{"ratingKey":"22","title":"Show B","guid":"com.plexapp.agents.thetvdb://702?lang=en","viewedLeafCount":0}"#.into(),
            ]),
            "/library/sections/2/all?type=4" => {
                let ep = |show: u32, n: u32, v: &str, ch: u32| {
                    format!(
                        r#"{{"ratingKey":"9{n}","grandparentRatingKey":"{show}","Media":[{{"videoCodec":"{v}","audioCodec":"aac","audioChannels":{ch},"Part":[{{"size":100,"file":"/mnt/tv/Show {show}/Season 1/{n}.mkv"}}]}}]}}"#
                    )
                };
                wrap(vec![ep(21, 1, "hevc", 2), ep(21, 2, "h264", 2), ep(21, 3, "hevc", 2), ep(22, 4, "av1", 8)])
            }
            "/library/sections/1/refresh" => (200, String::new()),
            _ => (404, String::new()),
        }
    })
}

fn tautulli_server(old: bool) -> (String, Log) {
    serve(move |_, p, h| {
        let ok = if old { p.contains("apikey=tk") } else { h.contains("X-Api-Key: tk") };
        if !ok {
            let m = if old && !p.contains("apikey=") { "Parameter apikey is required" } else { "Invalid apikey" };
            return (401, format!(r#"{{"response":{{"result":"error","message":"{m}","data":{{}}}}}}"#));
        }
        let rows = [
            r#"{"media_type":"movie","rating_key":12,"title":"Seen By Key","year":2019,"date":1650000000,"live":0}"#,
            r#"{"media_type":"movie","rating_key":999,"title":"Re-Added &amp; Again","year":"2018","date":1660000000,"live":0}"#,
            r#"{"media_type":"movie","rating_key":998,"title":"Same Name","year":1999,"date":1660000001,"live":0}"#,
            r#"{"media_type":"episode","rating_key":94,"grandparent_rating_key":22,"grandparent_title":"Show B","year":2020,"date":1670000000,"live":0}"#,
            r#"{"media_type":"episode","rating_key":95,"grandparent_rating_key":"22","grandparent_title":"Show B","year":2021,"date":1680000000,"live":0}"#,
            r#"{"media_type":"track","rating_key":1,"title":"Song","date":1690000000}"#,
        ];
        let start: usize = p.split("&start=").nth(1).and_then(|s| s.split('&').next()).map(|s| s.parse().unwrap()).unwrap_or(0);
        let page: Vec<&str> = rows.iter().skip(start).take(4).copied().collect();
        (200, format!(r#"{{"response":{{"result":"success","message":null,"data":{{"recordsFiltered":6,"data":[{}]}}}}}}"#, page.join(",")))
    })
}

fn arr_server(app: &'static str, noun: &'static str, list: &'static str, one: &'static str) -> (String, Log) {
    serve(move |m, p, h| {
        if !h.contains("X-Api-Key: ak") {
            return (401, String::new());
        }
        if p == "/api/v3/system/status" {
            return (200, format!(r#"{{"appName":"{app}","version":"5.1"}}"#));
        }
        if p == format!("/api/v3/{noun}") {
            return (200, list.into());
        }
        match m {
            "GET" if p.starts_with(&format!("/api/v3/{noun}/")) => (200, one.into()),
            "DELETE" => (200, "{}".into()),
            _ => (404, String::new()),
        }
    })
}

const RADARR: &str = r#"[
 {"id":1,"tmdbId":501,"path":"D:\\Films\\Never Seen (2020)","sizeOnDisk":777},
 {"id":2,"tmdbId":502,"path":"/movies/Seen By Key (2019)","sizeOnDisk":1},
 {"id":4,"tmdbId":504,"imdbId":"tt0000504","path":"D:\\Films\\Owner Watched (2017)"},
 {"id":6,"tmdbId":506,"path":"F:\\Other\\Different Folder"},
 {"id":9,"tmdbId":508,"path":"/films/Elsewhere","movieFile":{"relativePath":"swat.1080p.mkv"}},
 {"id":10,"tmdbId":509,"path":"/films/Dots..."},
 {"id":8,"tmdbId":507,"path":"D:\\Films\\Twin (2005)"}]"#;
const SONARR: &str = r#"[{"id":7,"tvdbId":701,"path":"/data/tv/Show 21","statistics":{"sizeOnDisk":300}}]"#;

fn servers() -> (Servers, Log, Log) {
    let (r, rl) = arr_server("Radarr", "movie", RADARR, r#"{"id":1,"tmdbId":501}"#);
    let (so, sl) = arr_server("Sonarr", "series", SONARR, r#"{"id":7,"tvdbId":999}"#);
    let s = Servers {
        plex: srv(&plex_server().0, " pt "),
        tautulli: srv(&tautulli_server(false).0, "tk"),
        radarr: srv(&format!("{r}/"), "ak"),
        sonarr: srv(&so, "ak"),
    };
    (s, rl, sl)
}

#[test]
fn loads_matches_and_deletes() {
    let (s, rl, sl) = servers();
    let d = load(&s, &|_| {}).unwrap();
    assert_eq!(d.libraries.iter().map(|l| l.title.as_str()).collect::<Vec<_>>(), ["Films", "Anime", "4K Films"]);
    assert_eq!(d.items.len(), 13);
    assert_eq!(d.since, 1650000000);
    assert!(d.notes.is_empty(), "{:?}", d.notes);
    let get = |k: &str| d.items.iter().find(|i| i.key == k).unwrap();

    assert_eq!(get("11").plays, 0);
    assert_eq!((get("12").plays, get("12").last), (1, 1650000000));
    assert_eq!((get("13").plays, get("13").last), (1, 1660000000), "found by name after Plex gave it a new key");
    assert_eq!((get("14").plays, get("14").last), (2, 1710000000), "watched by the owner");
    assert_eq!(get("16").plays, 0, "a film with the same name from another year");
    assert_eq!((get("22").plays, get("22").last), (2, 1680000000));
    assert_eq!(get("21").plays, 0);

    let a = get("21");
    assert_eq!((a.size, a.video.as_str(), a.audio.as_str(), a.channels.as_str()), (300, "Mixed", "AAC", "Stereo"));
    assert_eq!((get("22").video.as_str(), get("22").channels.as_str()), ("AV1", "7.1"));
    assert_eq!((get("11").video.as_str(), get("11").audio.as_str(), get("11").channels.as_str()), ("HEVC", "EAC3", "5.1"));

    let id = |k: &str| get(k).link.as_ref().map(|l| l.id);
    assert_eq!(id("11"), Some(1));
    assert_eq!(id("31"), None, "the 4K copy isn't the one Radarr has");
    assert_eq!(id("12"), Some(2), "same folder name through Docker");
    assert_eq!(id("14"), Some(4), "matched by IMDb ID");
    assert_eq!(id("15"), None);
    assert_eq!(id("16"), None, "right film, different folder");
    assert_eq!((id("17"), id("18")), (None, None), "two editions in one folder");
    assert_eq!((id("19"), id("20")), (Some(9), Some(10)), "same file name; Windows drops trailing dots");
    for (k, w) in [("15", "no TMDB ID"), ("16", "different folder, F:"), ("17", "more than one copy"), ("22", "Not in Sonarr")] {
        assert!(get(k).why.contains(w), "{k}: {}", get(k).why);
    }
    assert_eq!(id("21"), Some(7));
    assert_eq!(id("22"), None);

    delete(&s, get("11").link.as_ref().unwrap(), true).unwrap();
    let last = rl.lock().unwrap().last().unwrap().clone();
    assert_eq!(last, "DELETE /api/v3/movie/1?deleteFiles=true&addImportExclusion=true");

    // Sonarr's entry 7 is now a different show, so nothing must be deleted.
    assert!(delete(&s, get("21").link.as_ref().unwrap(), true).unwrap_err().contains("changed"));
    assert!(!sl.lock().unwrap().iter().any(|l| l.starts_with("DELETE")));
    plex_rescan(&s.plex, "1").unwrap();
}

#[test]
fn stops_without_history() {
    let (mut s, _, _) = servers();
    s.tautulli.key = "wrong".into();
    assert_eq!(load(&s, &|_| {}).unwrap_err(), "Tautulli: The API key was refused");
    s.tautulli.url = "http://127.0.0.1:1".into();
    assert!(load(&s, &|_| {}).unwrap_err().starts_with("Tautulli: Nothing answered"));
}

#[test]
fn arr_problem_only_turns_off_deleting() {
    let (mut s, _, _) = servers();
    std::mem::swap(&mut s.sonarr, &mut s.radarr);
    let d = load(&s, &|_| {}).unwrap();
    assert!(d.items.iter().all(|i| i.link.is_none()));
    assert!(d.notes[0].contains("That's Sonarr, not Radarr") && d.items[0].why == "Radarr couldn't be read");
    s.radarr.url.clear();
    assert!(load(&s, &|_| {}).unwrap().items[0].why.contains("isn't set up"));
}

#[test]
fn tests_connections() {
    let (s, _, _) = servers();
    assert_eq!(test(Service::Plex, &s.plex).unwrap(), "Connected, 3 libraries");
    assert_eq!(test(Service::Tautulli, &s.tautulli).unwrap(), "Connected");
    assert_eq!(test(Service::Sonarr, &s.sonarr).unwrap(), "Connected, version 5.1");
    assert!(test(Service::Plex, &srv(&s.plex.url, "bad")).unwrap_err().contains("refused"));
    assert!(test(Service::Radarr, &srv(&s.sonarr.url, "ak")).unwrap_err().contains("Sonarr"));
    assert!(test(Service::Plex, &srv("", "")).is_err());
    assert!(test(Service::Plex, &srv(&s.plex.url, "pt\nurl = x")).unwrap_err().contains("aren't allowed"));
    assert_eq!(test(Service::Tautulli, &srv(&tautulli_server(true).0, "tk")).unwrap(), "Connected");
}

#[test]
fn log_has_no_secrets() {
    let dir = std::env::temp_dir().join(format!("fmm-log-{}", std::process::id()));
    std::env::set_var("FMM_DATA_DIR", &dir);
    fmm_core::log::set(true);
    let _ = test(Service::Tautulli, &srv(&tautulli_server(true).0, "tk"));
    let _ = test(Service::Tautulli, &srv("http://127.0.0.1:1", "SECRETKEY"));
    let t = std::fs::read_to_string(fmm_core::log::file()).unwrap();
    fmm_core::log::set(false);
    assert!(t.contains("GET http://127.0.0.1") && !t.contains("SECRETKEY") && !t.contains("apikey="), "{t}");
    let _ = std::fs::remove_dir_all(dir);
}

fn item(key: &str, kind: Kind, ids: Ids, files: &[&str]) -> Item {
    let files = files.iter().map(|f| f.to_string()).collect();
    Item {
        key: key.into(), lib: 0, kind, title: key.into(), year: 2000, added: 1, thumb: String::new(), size: 5, video: String::new(), audio: String::new(),
        channels: String::new(), plays: 0, last: 0, ids, files, link: None, why: String::new(), can_link: true,
    }
}

#[test]
fn only_links_a_folder_of_its_own() {
    let id = Ids::default;
    let v = [
        item("own", Kind::Movie, id(), &["D:\\Movies\\Own (2000)\\a.mkv"]),
        item("loose1", Kind::Movie, id(), &["D:\\Movies\\one.mkv"]),
        item("loose2", Kind::Movie, id(), &["D:\\Movies\\two.mkv"]),
        item("root", Kind::Movie, id(), &["E:\\film.mkv"]),
        item("split", Kind::Movie, id(), &["D:\\A\\x.mkv", "D:\\B\\x.mkv"]),
        item("show", Kind::Show, id(), &["D:\\TV\\Show\\Season 01\\a.mkv", "D:\\TV\\Show\\Specials\\b.mkv"]),
        item("flat", Kind::Show, id(), &["D:\\TV\\Series of Events\\a.mkv"]),
        item("bare", Kind::Show, id(), &["D:\\TV\\Season 1\\a.mkv"]),
        item("none", Kind::Movie, id(), &[]),
    ];
    let got: Vec<String> = (0..v.len()).map(|n| own_folder(&v, n).map(|d| d.join("/")).unwrap_or_else(|_| "no".into())).collect();
    assert_eq!(got, ["d/movies/own2000", "no", "no", "no", "no", "d/tv/show", "d/tv/seriesofevents", "no", "no"]);
}

#[test]
fn links_titles() {
    let (url, log) = serve(|m, p, h| {
        let body = h.split("\r\n\r\n").nth(1).unwrap_or("");
        match (m, p) {
            (_, "/api/v3/system/status") => (200, r#"{"appName":"Radarr","version":"5.1"}"#.into()),
            (_, "/api/v3/qualityprofile") => (200, r#"[{"id":1,"name":"Any"},{"id":4,"name":"HD-1080p"}]"#.into()),
            (_, "/api/v3/rootfolder") => (200, r#"[{"path":"/films","unmappedFolders":[{"path":"/films/Own (2000)"},{"path":"/films/Bad"},{"path":"/films/Same"}]},{"path":"/b","unmappedFolders":[{"path":"/b/Same"}]}]"#.into()),
            ("GET", "/api/v3/movie/lookup/tmdb?tmdbId=7") => (200, r#"{"title":"Ówn \"q\"","tmdbId":7,"id":0,"rootFolderPath":"x","folder":"y"}"#.into()),
            ("GET", "/api/v3/movie/lookup/tmdb?tmdbId=8") => (200, r#"{"title":"Other","tmdbId":99}"#.into()),
            ("POST", "/api/v3/movie") => {
                let j = Json::parse(body).unwrap();
                assert_eq!((j.get("path").text().as_str(), j.get("qualityProfileId").int(), j.get("title").text().as_str()), ("/films/Own (2000)", 4, "Ówn \"q\""));
                assert_eq!((j.get("monitored"), j.get("addOptions").get("searchForMovie"), j.get("folder")), (&Json::Bool(false), &Json::Bool(false), &Json::Null));
                (201, r#"{"id":55,"tmdbId":7}"#.into())
            }
            _ => (404, String::new()),
        }
    });
    let s = Servers { radarr: srv(&url, "ak"), ..Default::default() };
    let mut l = Linker::new(&s, Manager::Radarr, 0, false).unwrap();
    let tmdb = |n| Ids { tmdb: n, ..Default::default() };
    let v = [
        item("a", Kind::Movie, tmdb(7), &["D:\\Movies\\Own (2000)\\a.mkv"]),
        item("b", Kind::Movie, tmdb(8), &["D:\\Movies\\Bad\\a.mkv"]),
        item("c", Kind::Movie, tmdb(7), &["D:\\Movies\\Same\\a.mkv"]),
    ];
    let mut add = |n: usize| l.add(&v[n], &own_folder(&v, n).unwrap(), false);
    let k = add(0).unwrap();
    assert_eq!((k.id, k.check_id), (55, 7));
    assert!(add(0).unwrap_err().contains("can't see its folder"), "already used");
    assert!(add(1).unwrap_err().contains("couldn't find it online"), "a different film came back");
    assert!(add(2).unwrap_err().contains("more than one folder"));
    assert_eq!(log.lock().unwrap().iter().filter(|l| l.starts_with("POST")).count(), 1);
}

#[test]
fn links_anime_to_sonarr() {
    let (url, _) = serve(|m, p, h| match (m, p) {
        (_, "/api/v3/system/status") => (200, r#"{"appName":"Sonarr","version":"3.0.9"}"#.into()),
        (_, "/api/v3/qualityprofile") => (200, r#"[{"id":1,"name":"Any"},{"id":2,"name":"SD"}]"#.into()),
        (_, "/api/v3/languageprofile") => (200, r#"[{"id":3}]"#.into()),
        (_, "/api/v3/rootfolder") => (200, r#"[{"unmappedFolders":[{"path":"D:\\Anime\\Show"}]}]"#.into()),
        ("GET", "/api/v3/series/lookup?term=tvdb%3A5") => (200, r#"[{"tvdbId":6},{"tvdbId":5,"title":"Show"}]"#.into()),
        ("POST", _) => {
            let j = Json::parse(h.split("\r\n\r\n").nth(1).unwrap()).unwrap();
            let ok = j.get("seriesType").text() == "anime" && j.get("languageProfileId").int() == 3 && j.get("qualityProfileId").int() == 2 && j.get("path").text() == "D:\\Anime\\Show";
            if ok { (400, r#"[{"errorMessage":"Disk is full"}]"#.into()) } else { (500, String::new()) }
        }
        _ => (404, String::new()),
    });
    let s = Servers { sonarr: srv(&url, "ak"), ..Default::default() };
    let v = [item("s", Kind::Show, Ids { tvdb: 5, ..Default::default() }, &["D:\\Anime\\Show\\Season 1\\a.mkv"])];
    let other = [item("s", Kind::Show, Ids { tvdb: 5, ..Default::default() }, &["E:\\Copy\\Show\\a.mkv"])];
    let e = Linker::new(&s, Manager::Sonarr, 2, true).unwrap().add(&other[0], &own_folder(&other, 0).unwrap(), true).unwrap_err();
    assert!(e.contains("can't see its folder"), "a copy on another drive");
    let e = Linker::new(&s, Manager::Sonarr, 2, true).unwrap().add(&v[0], &own_folder(&v, 0).unwrap(), true).unwrap_err();
    assert_eq!(e, "Sonarr refused it. Disk is full");
}
