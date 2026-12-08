use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// (year, month, day) of a Unix time.
pub fn civil(t: i64) -> (i64, u32, u32) {
    let z = t.div_euclid(86400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// "14 Nov 2026"
pub fn date(t: i64) -> String {
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    if t <= 0 {
        return String::new();
    }
    let (y, m, d) = civil(t);
    format!("{d} {} {y}", M[m as usize - 1])
}

/// "58.2 GB". Uses the same units as File Explorer.
pub fn size(b: u64) -> String {
    let gb = b as f64 / 1_073_741_824.0;
    if b == 0 {
        "0 GB".into()
    } else if gb >= 1000.0 {
        format!("{:.2} TB", gb / 1024.0)
    } else if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", (b as f64 / 1_048_576.0).max(1.0))
    }
}

/// Where settings and logs are kept: %APPDATA%\FlashMediaManager
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("FMM_DATA_DIR") {
        return PathBuf::from(d);
    }
    if let Some(a) = std::env::var_os("APPDATA") {
        return PathBuf::from(a).join("FlashMediaManager");
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("FlashMediaManager")
}

/// Percent-encode a value for an address.
pub fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_sizes() {
        assert_eq!(date(1_794_614_400), "14 Nov 2026");
        assert_eq!(date(951_782_400), "29 Feb 2000");
        assert_eq!(date(1), "1 Jan 1970");
        assert_eq!(date(0), "");
        assert_eq!(size(62_491_000_000), "58.2 GB");
        assert_eq!(size(500_000_000), "477 MB");
        assert_eq!(size(2_199_023_255_552), "2.00 TB");
        assert_eq!(enc("/a b&c"), "%2Fa%20b%26c");
    }
}
