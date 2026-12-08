//! Web requests through curl.
//!
//! The address, token and keys go to curl through its input, not its command
//! line, so other programs on the PC can't read them from the process list.

use crate::log;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

fn curl() -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Windows"));
        root.join("System32").join("curl.exe")
    } else {
        PathBuf::from("curl")
    }
}

/// "server:32400/" becomes "http://server:32400"
pub fn clean_base(s: &str) -> String {
    let s = s.trim().trim_end_matches('/');
    if s.is_empty() {
        return String::new();
    }
    let l = s.to_ascii_lowercase();
    if l.starts_with("http://") || l.starts_with("https://") {
        s.to_string()
    } else {
        format!("http://{s}")
    }
}

fn quote(s: &str) -> Result<String, String> {
    if s.chars().any(|c| c.is_control()) {
        return Err("The address, token or key contains characters that aren't allowed".into());
    }
    Ok(format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")))
}

/// The address without its ?part, for the log.
fn shown(url: &str) -> &str {
    url.split('?').next().unwrap_or(url)
}

pub fn request(method: &str, url: &str, headers: &[(&str, &str)], max_secs: u32) -> Result<Reply, String> {
    send(method, url, headers, max_secs, None)
}

pub fn send(method: &str, url: &str, headers: &[(&str, &str)], max_secs: u32, json: Option<&str>) -> Result<Reply, String> {
    let mut cfg = format!("url = {}\nrequest = {}\n", quote(url)?, quote(method)?);
    for (k, v) in headers {
        cfg.push_str(&format!("header = {}\n", quote(&format!("{k}: {v}"))?));
    }
    if let Some(j) = json {
        cfg.push_str(&format!("header = \"Content-Type: application/json\"\ndata-raw = {}\n", quote(j)?));
    }
    cfg.push_str(&format!(
        "silent\nshow-error\ngloboff\ncompressed\nproto = \"=http,https\"\nconnect-timeout = 8\nmax-time = {max_secs}\nwrite-out = \"\\n%{{http_code}}\"\n"
    ));
    if cfg!(windows) {
        // Home servers are often offline from the certificate revocation lists.
        cfg.push_str("ssl-revoke-best-effort\n");
    }
    let mut cmd = Command::new(curl());
    cmd.args(["-q", "-K", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let run = || -> std::io::Result<std::process::Output> {
        let mut child = cmd.spawn()?;
        if let Some(mut i) = child.stdin.take() {
            i.write_all(cfg.as_bytes())?;
        }
        child.wait_with_output()
    };
    let started = std::time::Instant::now();
    let out = { run }().map_err(|e| format!("Couldn't start curl ({e})"))?;
    if !out.status.success() {
        let e = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let msg = match out.status.code() {
            Some(6) => "Can't find that server. Check the address".to_string(),
            Some(7) => "Nothing answered at that address. Check the port, and that it's running".to_string(),
            Some(28) => "It took too long to answer".to_string(),
            Some(3) => "That address isn't valid".to_string(),
            Some(35 | 60) => format!("Secure connection failed. {e}"),
            _ => e,
        };
        log::write(&format!("{method} {} failed: {msg}", shown(url)));
        return Err(msg);
    }
    let cut = out.stdout.iter().rposition(|&b| b == b'\n').ok_or("curl gave no status")?;
    let status = String::from_utf8_lossy(&out.stdout[cut + 1..]).trim().parse().unwrap_or(0);
    let mut body = out.stdout;
    body.truncate(cut);
    log::write(&format!("{method} {} -> {status}, {} KB, {} ms", shown(url), body.len() / 1024, started.elapsed().as_millis()));
    Ok(Reply { status, body })
}

/// Turn a reply that isn't a success into a plain message.
pub fn check(r: &Reply) -> Result<(), String> {
    match r.status {
        200..=299 => Ok(()),
        300..=399 => Err("That address redirects somewhere else. If you use https, start the address with https://".into()),
        401 | 403 => Err("The token or API key was refused".into()),
        404 => Err("Not found at that address. Check the port and any URL base".into()),
        s => Err(format!("The server answered with error {s}")),
    }
}
