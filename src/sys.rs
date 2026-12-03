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

const APP_KEY: &str = r"Software\GotifyLite";
const DATA_VALUE: &str = "DataDir";

fn default_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("GotifyLite")
}

/// Dossier personnalisé choisi par l'utilisateur (tout y est regroupé), sinon `None`.
pub fn custom_data_dir() -> Option<PathBuf> {
    reg_get_str(APP_KEY, DATA_VALUE).filter(|s| !s.trim().is_empty()).map(PathBuf::from)
}

fn ensure(p: PathBuf) -> PathBuf {
    let _ = std::fs::create_dir_all(&p);
    p
}
/// Réglages (config.json).
pub fn roaming_dir() -> PathBuf {
    ensure(custom_data_dir().unwrap_or_else(|| default_dir("APPDATA")))
}
/// État, icônes, journal.
pub fn local_dir() -> PathBuf {
    ensure(custom_data_dir().unwrap_or_else(|| default_dir("LOCALAPPDATA")))
}

/// Fichiers gérés par l'appli (chemins relatifs au dossier) : réglages puis données locales.
const ROAMING_FILES: &[&str] = &["config.json"];
const LOCAL_FILES: &[&str] = &["state.json", "window.json", "icon.png", "gotify-lite.log", "gotify-lite.log.old"];

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        if e.file_type()?.is_file() {
            std::fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(())
}

/// Déplace les données vers `target` (`None` = emplacements par défaut de Windows).
/// Copie d'abord tout, bascule ensuite, et ne supprime les anciens fichiers qu'en cas de succès.
pub fn migrate_data(target: Option<PathBuf>) -> Result<PathBuf, String> {
    let (old_r, old_l) = (roaming_dir(), local_dir());
    let (new_r, new_l) = match &target {
        Some(t) => (t.clone(), t.clone()),
        None => (default_dir("APPDATA"), default_dir("LOCALAPPDATA")),
    };
    let same = |a: &Path, b: &Path| a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(x, y)| x == y) || a == b;
    if same(&old_r, &new_r) && same(&old_l, &new_l) {
        return Err(t!("C'est déjà le dossier utilisé.").into());
    }
    for d in [&new_r, &new_l] {
        std::fs::create_dir_all(d).map_err(|e| tf!("Impossible de créer {} : {}", d.display(), e))?;
        let probe = d.join(".gotify-lite-test");
        std::fs::write(&probe, b"ok").map_err(|e| tf!("Dossier non accessible en écriture : {}", e))?;
        let _ = std::fs::remove_file(probe);
    }
    let copy = |from: &Path, to: &Path, names: &[&str]| -> Result<(), String> {
        for n in names {
            let src = from.join(n);
            if src.exists() && !same(&src, &to.join(n)) {
                std::fs::copy(&src, to.join(n)).map_err(|e| tf!("Copie de {} : {}", n, e))?;
            }
        }
        Ok(())
    };
    copy(&old_r, &new_r, ROAMING_FILES)?;
    copy(&old_l, &new_l, LOCAL_FILES)?;
    if old_l.join("icons").is_dir() && !same(&old_l.join("icons"), &new_l.join("icons")) {
        copy_dir(&old_l.join("icons"), &new_l.join("icons")).map_err(|e| tf!("Copie des icônes : {}", e))?;
    }

    // Bascule.
    match &target {
        Some(t) => {
            if !reg_set_str(APP_KEY, Some(DATA_VALUE), &t.display().to_string()) {
                return Err(t!("Impossible d'enregistrer le nouveau dossier dans le registre.").into());
            }
        }
        None => reg_delete_value(APP_KEY, DATA_VALUE),
    }
    register_app(&local_dir().join("icon.png"));

    // Nettoyage de l'ancien emplacement (uniquement nos fichiers).
    for (dir, names, new) in [(&old_r, ROAMING_FILES, &new_r), (&old_l, LOCAL_FILES, &new_l)] {
        if same(dir, new) {
            continue;
        }
        for n in names {
            let _ = std::fs::remove_file(dir.join(n));
        }
    }
    if !same(&old_l, &new_l) {
        let _ = std::fs::remove_dir_all(old_l.join("icons"));
    }
    for d in [&old_r, &old_l] {
        let _ = std::fs::remove_dir(d); // seulement s'il est vide
    }
    Ok(new_l)
}

/// Sélecteur de dossier natif Windows (bloquant : à appeler hors du thread de l'interface).
pub fn pick_folder(start: &Path) -> Option<PathBuf> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dlg.GetOptions().ok()?;
        dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        let _ = dlg.SetTitle(&HSTRING::from(t!("Choisir le dossier des données de Gotify Lite")));
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start.as_os_str()), None) {
            let _ = dlg.SetFolder(&item);
        }
        dlg.Show(None).ok()?;
        let item = dlg.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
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

/// `AAAA-MM-JJ` → date courte dans l'ordre habituel de la langue.
fn short_date(d: &str) -> String {
    short_date_in(d, crate::i18n::current())
}

fn short_date_in(d: &str, lang: crate::i18n::Lang) -> String {
    use crate::i18n::Lang;
    let (y, m, day) = (&d[..4], &d[5..7], &d[8..10]);
    match lang {
        Lang::En => {
            const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            let name = m.parse::<usize>().ok().and_then(|i| MONTHS.get(i.wrapping_sub(1))).unwrap_or(&"?");
            format!("{name} {}, {y}", day.trim_start_matches('0'))
        }
        Lang::De => format!("{day}.{m}.{y}"),
        Lang::Nl => format!("{day}-{m}-{y}"),
        Lang::Fr | Lang::Es => format!("{day}/{m}/{y}"),
    }
}

pub fn relative_time(date: &str) -> String {
    let Some(t) = parse_rfc3339(date) else { return String::new() };
    let diff = now_unix() as i64 - t;
    match diff {
        i64::MIN..=44 => t!("à l'instant").into(),
        45..=3599 => tf!("il y a {} min", (diff + 30) / 60),
        3600..=86399 => tf!("il y a {} h", diff / 3600),
        86400..=172799 => t!("hier").into(),
        _ if diff < 30 * 86400 => tf!("il y a {} j", diff / 86400),
        _ => date.get(..10).map(short_date).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_dates() {
        use crate::i18n::Lang;
        assert_eq!(short_date_in("2026-03-02", Lang::En), "Mar 2, 2026");
        assert_eq!(short_date_in("2026-03-12", Lang::Fr), "12/03/2026");
        assert_eq!(short_date_in("2026-03-12", Lang::De), "12.03.2026");
    }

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
    use windows::Win32::System::Threading::{CreateEventW, ResetEvent};
    unsafe {
        let h = CreateEventW(None, true, false, &HSTRING::from(QUIT_EVENT)).ok()?;
        // L'évènement peut rester signalé si un autre processus garde un handle ouvert
        // après un arrêt : le nouveau service (seule instance) le réarme.
        let _ = ResetEvent(h);
        Some(h)
    }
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


#[cfg(test)]
mod migrate_tests {
    use super::*;

    /// Modifie HKCU\Software\GotifyLite le temps du test : arrêter Gotify Lite avant.
    /// `cargo test migrate -- --ignored --test-threads=1`
    #[test]
    #[ignore]
    fn migrate_roundtrip() {
        let base = std::env::temp_dir().join(format!("gl-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        unsafe {
            std::env::set_var("APPDATA", base.join("roaming"));
            std::env::set_var("LOCALAPPDATA", base.join("local"));
        }
        let before = custom_data_dir();
        assert!(before.is_none(), "un dossier personnalisé est déjà configuré : test annulé");
        std::fs::write(roaming_dir().join("config.json"), "{}").unwrap();
        std::fs::write(local_dir().join("state.json"), "{}").unwrap();
        std::fs::write(local_dir().join("window.json"), "{}").unwrap();
        std::fs::create_dir_all(local_dir().join("icons")).unwrap();
        std::fs::write(local_dir().join("icons").join("1-a.png"), "x").unwrap();
        std::fs::write(local_dir().join("autre-fichier.txt"), "à garder").unwrap();

        let target = base.join("D").join("GotifyLite");
        let r = migrate_data(Some(target.clone()));
        assert_eq!(r.as_deref().ok(), Some(target.as_path()), "{r:?}");
        assert_eq!(custom_data_dir().as_deref(), Some(target.as_path()));
        for f in ["config.json", "state.json", "window.json", "icons/1-a.png"] {
            assert!(target.join(f).exists(), "{f} manquant");
        }
        assert!(!base.join("roaming/GotifyLite/config.json").exists(), "ancien config non supprimé");
        assert!(!base.join("local/GotifyLite/icons").exists(), "anciennes icônes non supprimées");
        assert!(base.join("local/GotifyLite/autre-fichier.txt").exists(), "fichier étranger supprimé !");
        assert!(migrate_data(Some(target.clone())).is_err(), "même dossier accepté");

        let back = migrate_data(None).unwrap();
        assert!(custom_data_dir().is_none());
        assert_eq!(back, base.join("local").join("GotifyLite"));
        assert!(base.join("roaming/GotifyLite/config.json").exists());
        assert!(base.join("local/GotifyLite/icons/1-a.png").exists());
        assert!(!target.join("config.json").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
