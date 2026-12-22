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
    /// SHA-256 GitHub lists for it (lower-case hex; empty if there isn't one)
    pub sha256: String,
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
        (l.ends_with(".exe") && l.contains("setup") && url.starts_with(PAGE)).then(|| ((url, name), checksum(&a.get("digest").text())))
    });
    let (installer, sha256) = installer.map_or((None, String::new()), |(i, s)| (Some(i), s));
    Ok(Release { version: tag.trim_start_matches(['v', 'V']).to_string(), installer, sha256 })
}

/// "sha256:AB12…" as GitHub lists it -> "ab12…"; empty if it isn't one.
fn checksum(digest: &str) -> String {
    let h = digest.strip_prefix("sha256:").filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()));
    h.unwrap_or("").to_ascii_lowercase()
}

fn file_sha256(p: &std::path::Path) -> std::io::Result<String> {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    std::io::copy(&mut std::fs::File::open(p)?, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Download the installer and start it.
pub fn install(url: &str, name: &str, sha256: &str) -> Result<(), String> {
    if sha256.is_empty() {
        return Err("GitHub hasn't listed a checksum for this download yet. Try again later".into());
    }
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
    // Exactly the file that was released, not a damaged or swapped one
    if file_sha256(&dest).map_err(|e| format!("Couldn't check the download ({e})"))? != sha256 {
        let _ = std::fs::remove_file(&dest);
        return Err("The download doesn't match the released file, so it was thrown away. Try again".into());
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
        assert_eq!(r.sha256, "");
        assert!(read("{}").is_err());
        let h = "AB".repeat(32);
        let r = read(&format!(r#"{{"tag_name":"v2","assets":[{{"name":"a-Setup.exe","digest":"sha256:{h}","browser_download_url":"{PAGE}/s.exe"}}]}}"#)).unwrap();
        assert_eq!(r.sha256, h.to_lowercase());
        let f = std::env::temp_dir().join(format!("fmm-sum-{}", std::process::id()));
        std::fs::write(&f, "abc").unwrap();
        assert_eq!(file_sha256(&f).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let _ = std::fs::remove_file(f);
    }
}
