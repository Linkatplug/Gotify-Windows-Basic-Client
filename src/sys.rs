//! Petites intégrations Windows : dossiers, DPAPI, registre, instance unique, shell.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

pub const APP_NAME: &str = "Gotify Lite";
pub const AUMID: &str = "GotifyLite.Client";
pub const URL_SCHEME: &str = "gotify-lite";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "GotifyLite";

fn env_dir(var: &str) -> PathBuf {
    let base = std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let p = base.join("GotifyLite");
    let _ = std::fs::create_dir_all(&p);
    p
}
pub fn roaming_dir() -> PathBuf {
    env_dir("APPDATA")
}
pub fn local_dir() -> PathBuf {
    env_dir("LOCALAPPDATA")
}

pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

pub fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Minutes écoulées depuis minuit, heure locale.
pub fn local_minutes() -> u16 {
    let t = unsafe { GetLocalTime() };
    t.wHour * 60 + t.wMinute
}

/// Journal minimal, borné à ~256 Ko.
pub fn log(msg: &str) {
    let path = local_dir().join("gotify-lite.log");
    if std::fs::metadata(&path).map(|m| m.len() > 256 * 1024).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("log.old"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let t = unsafe { GetLocalTime() };
        let _ = writeln!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} [{}] {}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, std::process::id(), msg
        );
    }
}

// ---------- DPAPI ----------

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

pub fn protect(plain: &str) -> Option<String> {
    if plain.is_empty() {
        return Some(String::new());
    }
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: plain.len() as u32, pbData: plain.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(&input, w!("Gotify token"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData as _)));
        Some(hex(&v))
    }
}

pub fn unprotect(enc: &str) -> Option<String> {
    if enc.is_empty() {
        return Some(String::new());
    }
    let data = unhex(enc)?;
    unsafe {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData as _)));
        String::from_utf8(v).ok()
    }
}

// ---------- Registre (HKCU uniquement, aucun droit admin requis) ----------

pub fn reg_set_str(subkey: &str, name: Option<&str>, value: &str) -> bool {
    unsafe {
        let mut key = HKEY::default();
        let r = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        );
        if r.is_err() {
            return false;
        }
        let wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
        let name_h = name.map(HSTRING::from);
        let name_p = name_h.as_ref().map(|h| PCWSTR(h.as_ptr())).unwrap_or(PCWSTR::null());
        let ok = RegSetValueExW(key, name_p, None, REG_SZ, Some(bytes)).is_ok();
        let _ = RegCloseKey(key);
        ok
    }
}

pub fn reg_get_str(subkey: &str, name: &str) -> Option<String> {
    unsafe {
        let mut buf = vec![0u16; 2048];
        let mut size = (buf.len() * 2) as u32;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(subkey),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as _),
            Some(&mut size),
        );
        if r.is_err() {
            return None;
        }
        let len = (size as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

fn reg_delete_value(subkey: &str, name: &str) {
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(subkey), None, KEY_SET_VALUE, &mut key).is_ok() {
            let _ = RegDeleteValueW(key, &HSTRING::from(name));
            let _ = RegCloseKey(key);
        }
    }
}

pub fn exe_path() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
}

pub fn autostart_enabled() -> bool {
    reg_get_str(RUN_KEY, RUN_VALUE).is_some_and(|v| v.contains(&exe_path()))
}

pub fn set_autostart(on: bool) {
    if on {
        reg_set_str(RUN_KEY, Some(RUN_VALUE), &format!("\"{}\"", exe_path()));
    } else {
        reg_delete_value(RUN_KEY, RUN_VALUE);
    }
}

/// Inscrit l'appli auprès de Windows : identité de notification (nom + icône visibles
/// dans Paramètres > Notifications) et protocole `gotify-lite:` pour le clic sur un toast.
pub fn register_app(icon_png: &Path) {
    let aumid_key = format!(r"Software\Classes\AppUserModelId\{AUMID}");
    reg_set_str(&aumid_key, Some("DisplayName"), APP_NAME);
    reg_set_str(&aumid_key, Some("IconUri"), &icon_png.display().to_string());
    reg_set_str(&aumid_key, Some("IconBackgroundColor"), "FF2B6CB0");

    let proto = format!(r"Software\Classes\{URL_SCHEME}");
    reg_set_str(&proto, None, &format!("URL:{APP_NAME}"));
    reg_set_str(&proto, Some("URL Protocol"), "");
    reg_set_str(&format!(r"{proto}\shell\open\command"), None, &format!("\"{}\" --ui", exe_path()));
}

// ---------- Divers ----------

/// Retourne `None` si une autre instance détient déjà ce nom.
pub fn single_instance(name: &str) -> Option<HANDLE> {
    unsafe {
        let h = CreateMutexW(None, false, &HSTRING::from(name)).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS { None } else { Some(h) }
    }
}

pub fn open_url(url: &str) {
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

pub fn spawn_ui() {
    spawn_with("--ui");
}

pub fn spawn_settings() {
    spawn_with("--settings");
}

fn spawn_with(arg: &str) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new(std::env::current_exe().unwrap_or_default())
        .arg(arg)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn();
}

pub fn spawn_daemon() {
    let _ = std::process::Command::new(std::env::current_exe().unwrap_or_default()).spawn();
}

// ---------- Dates ----------

/// Parse un horodatage RFC 3339 (format Gotify) en secondes unix.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let num = |a: usize, n: usize| -> Option<i64> { s.get(a..a + n)?.parse().ok() };
    if b.len() < 19 {
        return None;
    }
    let (y, mo, d, h, mi, se) = (num(0, 4)?, num(5, 2)?, num(8, 2)?, num(11, 2)?, num(14, 2)?, num(17, 2)?);
    let mut i = 19;
    if b.get(i) == Some(&b'.') {
        i += 1;
        while b.get(i).is_some_and(|c| c.is_ascii_digit()) {
            i += 1;
        }
    }
    let offset = match b.get(i) {
        Some(b'Z') | Some(b'z') | None => 0,
        Some(&c) if c == b'+' || c == b'-' => {
            let sign = if c == b'-' { -1 } else { 1 };
            sign * (num(i + 1, 2)? * 3600 + num(i + 4, 2)? * 60)
        }
        _ => return None,
    };
    // Jours depuis l'époque (algorithme de Howard Hinnant).
    let (y2, m2) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + h * 3600 + mi * 60 + se - offset)
}

pub fn relative_time(date: &str) -> String {
    let Some(t) = parse_rfc3339(date) else { return String::new() };
    let diff = now_unix() as i64 - t;
    match diff {
        i64::MIN..=44 => "à l'instant".into(),
        45..=3599 => format!("il y a {} min", (diff + 30) / 60),
        3600..=86399 => format!("il y a {} h", diff / 3600),
        86400..=172799 => "hier".into(),
        _ if diff < 30 * 86400 => format!("il y a {} j", diff / 86400),
        _ => date.get(..10).map(|d| format!("{}/{}/{}", &d[8..10], &d[5..7], &d[..4])).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339("2026-12-01T18:21:00Z"), Some(1796149260));
        assert_eq!(parse_rfc3339("2026-12-01T19:21:00.123456789+01:00"), Some(1796149260));
        assert_eq!(parse_rfc3339("2024-02-29T12:00:00-05:30"), Some(1709227800));
        assert_eq!(parse_rfc3339("garbage"), None);
    }

    #[test]
    fn hex_roundtrip() {
        assert_eq!(unhex(&hex(&[0, 1, 254, 255])), Some(vec![0, 1, 254, 255]));
    }
}

// ---------- Coordination fenêtre <-> service ----------

pub const DAEMON_MUTEX: &str = r"Local\GotifyLite.Daemon";
const QUIT_EVENT: &str = r"Local\GotifyLite.Quit";

pub fn daemon_running() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(DAEMON_MUTEX)) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

/// Événement nommé que le service surveille pour s'arrêter proprement.
pub fn quit_event() -> Option<HANDLE> {
    use windows::Win32::System::Threading::CreateEventW;
    unsafe { CreateEventW(None, true, false, &HSTRING::from(QUIT_EVENT)).ok() }
}

pub fn quit_requested(ev: HANDLE) -> bool {
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::System::Threading::WaitForSingleObject;
    unsafe { WaitForSingleObject(ev, 0) == WAIT_OBJECT_0 }
}

pub fn stop_daemon() {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent};
    unsafe {
        if let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(QUIT_EVENT)) {
            let _ = SetEvent(h);
            let _ = CloseHandle(h);
        }
    }
}

/// Texte du presse-papiers Windows (CF_UNICODETEXT), nettoyé des espaces et retours à la ligne.
pub fn clipboard_text() -> Option<String> {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        OpenClipboard(None).ok()?;
        let res = (|| {
            let h: HANDLE = GetClipboardData(CF_UNICODETEXT).ok()?;
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() {
                return None;
            }
            let mut len = 0;
            while *p.add(len) != 0 {
                len += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            let _ = GlobalUnlock(g);
            Some(s)
        })();
        let _ = CloseClipboard();
        res.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }
}

#[cfg(test)]
mod clip_tests {
    /// Lancé à la main : `Set-Clipboard X; cargo test clipboard -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn clipboard() {
        println!("CLIP=[{}]", super::clipboard_text().unwrap_or_default());
    }
}

