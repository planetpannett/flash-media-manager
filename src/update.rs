//! Check GitHub for a newer release and download its installer.

use fmm_core::json::Json;
use std::path::PathBuf;
use std::process::Command;

pub const PAGE: &str = "https://github.com/planetpannett/flash-media-manager";
const API: &str = "https://api.github.com/repos/planetpannett/flash-media-manager/releases/latest";

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    /// (download address, file name) of the Setup .exe
    pub installer: Option<(String, String)>,
}

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn parts(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map_while(|p| p.parse().ok()).collect()
}

/// Is `remote` a later version than `local`?
pub fn newer(remote: &str, local: &str) -> bool {
    let (mut a, mut b) = (parts(remote), parts(local));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

/// The latest release, or None if there hasn't been one yet.
pub fn latest() -> Result<Option<Release>, String> {
    let r = fmm_core::http::request(
        "GET",
        API,
        &[("Accept", "application/vnd.github+json"), ("User-Agent", "FlashMediaManager")],
        20,
    )?;
    if r.status == 404 {
        return Ok(None);
    }
    if r.status != 200 {
        return Err(format!("GitHub answered with error {}", r.status));
    }
    read(&r.text()).map(Some)
}

fn read(text: &str) -> Result<Release, String> {
    let j = Json::parse(text).map_err(|_| "GitHub sent an unexpected answer".to_string())?;
    let tag = j.get("tag_name").text();
    if tag.is_empty() {
        return Err("GitHub sent an unexpected answer".into());
    }
    let installer = j.get("assets").arr().iter().find_map(|a| {
        let (name, url) = (a.get("name").text(), a.get("browser_download_url").text());
        let l = name.to_lowercase();
        (l.ends_with(".exe") && l.contains("setup") && url.starts_with(PAGE)).then_some((url, name))
    });
    Ok(Release { version: tag.trim_start_matches(['v', 'V']).to_string(), installer })
}

/// Download the installer and start it.
pub fn install(url: &str, name: &str) -> Result<(), String> {
    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || ".-_".contains(c) { c } else { '_' }).collect();
    let dest: PathBuf = std::env::temp_dir().join(safe);
    let mut cmd = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    cmd.args(["-q", "-sSLf", "--proto", "=https", "--proto-redir", "=https", "--max-time", "600", "-A", "FlashMediaManager", "-o"]);
    cmd.arg(&dest).arg(url);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let ok = cmd.status().map_err(|e| e.to_string())?.success();
    if !ok || std::fs::metadata(&dest).map(|m| m.len() < 500_000).unwrap_or(true) {
        return Err("The download didn't finish".into());
    }
    // Through Explorer, so Windows can ask for administrator rights.
    Command::new("explorer.exe").arg(&dest).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_release() {
        assert!(newer("v1.0.1", "1.0.0") && newer("1.10.0", "1.9.9") && newer("2", "1.9"));
        assert!(!newer("v1.0", "1.0.0") && !newer("0.9.9", "1.0.0"));
        let r = read(&format!(
            r#"{{"tag_name":"v1.2.0","assets":[{{"name":"a.txt","browser_download_url":"x"}},{{"name":"FlashMediaManager-Setup-1.2.0.exe","browser_download_url":"{PAGE}/releases/download/v1.2.0/s.exe"}}]}}"#
        ))
        .unwrap();
        assert_eq!(r.version, "1.2.0");
        assert!(r.installer.is_some());
        assert!(read("{}").is_err());
    }
}
