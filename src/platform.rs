//! The few things that need Windows itself.

/// Open a web page or a folder.
pub fn open(target: &str) {
    let program = if cfg!(windows) { "explorer.exe" } else { "xdg-open" };
    let _ = std::process::Command::new(program).arg(target).spawn();
}

/// Is Windows set to light mode? None if it can't be read.
#[cfg(windows)]
pub fn system_light() -> Option<bool> {
    let k = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .ok()?;
    let v: u32 = k.get_value("AppsUseLightTheme").ok()?;
    Some(v != 0)
}

#[cfg(not(windows))]
pub fn system_light() -> Option<bool> {
    None
}

/// Scramble tokens and keys with the Windows account, so the settings file is
/// no use to anyone else.
#[cfg(windows)]
mod dpapi {
    use std::ffi::c_void;

    #[repr(C)]
    struct Blob {
        len: u32,
        data: *mut u8,
    }

    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(i: *const Blob, d: *const u16, e: *const Blob, r: *mut c_void, p: *mut c_void, f: u32, o: *mut Blob) -> i32;
        fn CryptUnprotectData(i: *const Blob, d: *mut *mut u16, e: *const Blob, r: *mut c_void, p: *mut c_void, f: u32, o: *mut Blob) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(p: *mut c_void) -> *mut c_void;
    }

    const NO_UI: u32 = 1;

    pub fn run(data: &[u8], protect: bool) -> Option<Vec<u8>> {
        use std::ptr::{null, null_mut};
        let input = Blob { len: data.len() as u32, data: data.as_ptr() as *mut u8 };
        let mut out = Blob { len: 0, data: null_mut() };
        // SAFETY: both blobs outlive the call; Windows allocates `out`, freed below.
        unsafe {
            let ok = if protect {
                CryptProtectData(&input, null(), null(), null_mut(), null_mut(), NO_UI, &mut out)
            } else {
                CryptUnprotectData(&input, null_mut(), null(), null_mut(), null_mut(), NO_UI, &mut out)
            };
            if ok == 0 || out.data.is_null() {
                return None;
            }
            let v = std::slice::from_raw_parts(out.data, out.len as usize).to_vec();
            LocalFree(out.data as *mut c_void);
            Some(v)
        }
    }
}

#[cfg(not(windows))]
mod dpapi {
    pub fn run(data: &[u8], _protect: bool) -> Option<Vec<u8>> {
        Some(data.to_vec())
    }
}

pub fn protect(s: &str) -> Option<String> {
    if s.is_empty() {
        return Some(String::new());
    }
    Some(dpapi::run(s.as_bytes(), true)?.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn unprotect(s: &str) -> Option<String> {
    if s.is_empty() || !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    let raw: Option<Vec<u8>> = (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect();
    String::from_utf8(dpapi::run(&raw?, false)?).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys_survive_saving() {
        let p = super::protect("a-key é").unwrap();
        if cfg!(windows) {
            assert!(p.len() > 60);
        }
        assert_eq!(super::unprotect(&p).as_deref(), Some("a-key é"));
        assert_eq!(super::unprotect("zz"), None);
        assert_eq!(super::unprotect(""), None);
    }
}
