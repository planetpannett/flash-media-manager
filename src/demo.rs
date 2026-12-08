//! Pretend titles for checking the design.

use fmm_core::model::*;

pub fn data() -> Data {
    let libs = [("Films", Kind::Movie), ("TV Shows", Kind::Show), ("Anime", Kind::Show), ("Documentaries", Kind::Movie)];
    let rows: [(&str, i64, usize, i64, f64, &str, &str, &str, u64, i64); 14] = [
        ("The Salt Road", 2019, 0, 940, 58.2, "HEVC", "TrueHD", "7.1", 0, 0),
        ("Midnight at Pier Nine", 2021, 0, 600, 24.6, "HEVC", "EAC3", "5.1", 0, 0),
        ("Glass Harbour", 2016, 0, 790, 12.4, "H.264", "DTS", "5.1", 4, 24),
        ("Second Orbit", 2023, 0, 270, 61.8, "HEVC", "TrueHD", "7.1", 0, 0),
        ("A Quiet Invoice", 2025, 0, 20, 9.7, "H.264", "AAC", "Stereo", 0, 0),
        ("Copper Valley", 2018, 1, 1150, 142.5, "H.264", "AC3", "5.1", 0, 0),
        ("Night Desk", 2022, 1, 420, 66.3, "HEVC", "EAC3", "5.1", 37, 2),
        ("The Lockkeepers", 2020, 1, 240, 88.1, "Mixed", "Mixed", "Mixed", 0, 0),
        ("Paper Comet", 2021, 2, 510, 34.9, "HEVC", "AAC", "Stereo", 0, 0),
        ("Iron Lantern", 2017, 2, 880, 73.4, "HEVC", "FLAC", "Stereo", 52, 108),
        ("Ninth Bell Academy", 2024, 2, 120, 18.6, "AV1", "Opus", "Stereo", 0, 0),
        ("Under the Ice Shelf and Other Very Long Documentary Titles", 2020, 3, 660, 21.3, "HEVC", "EAC3", "5.1", 0, 0),
        ("How Bridges Fail", 2023, 3, 330, 15.8, "H.264", "AAC", "Stereo", 2, 308),
        ("The Last Signal Box", 2018, 3, 1020, 7.2, "H.264", "AC3", "Mono", 0, 0),
    ];
    let now = 1_796_700_000;
    Data {
        libraries: libs.iter().enumerate().map(|(n, l)| Library { key: n.to_string(), title: l.0.into(), kind: l.1 }).collect(),
        items: rows
            .iter()
            .enumerate()
            .map(|(n, r)| {
                let kind = libs[r.2].1;
                let size = (r.4 * 1_073_741_824.0) as u64;
                let manager = if kind == Kind::Movie { Manager::Radarr } else { Manager::Sonarr };
                Item {
                    key: n.to_string(),
                    lib: r.2,
                    kind,
                    title: r.0.into(),
                    year: r.1,
                    added: now - r.3 * 86400,
                    thumb: String::new(),
                    size,
                    video: r.5.into(),
                    audio: r.6.into(),
                    channels: r.7.into(),
                    plays: r.8,
                    last: if r.8 > 0 { now - r.9 * 86400 } else { 0 },
                    ids: Ids::default(),
                    files: vec![],
                    why: if n == 13 { "Not in Radarr".into() } else { String::new() },
                    can_link: n == 13,
                    link: (n != 13).then_some(Link { manager, id: 1, check_id: 1, size }),
                }
            })
            .collect(),
        since: 1_650_000_000,
        radarr_profiles: vec![(1, "Any".into()), (4, "HD-1080p".into())],
        sonarr_profiles: vec![(1, "Any".into()), (4, "HD-1080p".into())],
        notes: vec![],
    }
}
