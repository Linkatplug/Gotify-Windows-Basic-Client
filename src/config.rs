//! Configuration persistante (%APPDATA%\GotifyLite\config.json) et état runtime
//! partagé entre le processus de fond et la fenêtre (%LOCALAPPDATA%\GotifyLite\state.json).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::SystemTime;

use crate::sys;

pub const MUTE_FOREVER: u64 = u64::MAX;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub server_url: String,
    /// Token client chiffré avec DPAPI (lié à la session Windows), encodé en hex.
    pub token_enc: String,
    #[serde(skip)]
    pub token: String,
    pub accept_invalid_certs: bool,

    pub notifications: bool,
    /// En dessous : message ignoré (aucune notification).
    pub min_priority: u8,
    /// En dessous : notification discrète (centre de notifications, sans bannière).
    pub banner_min_priority: u8,
    /// À partir de : la notification reste à l'écran jusqu'à fermeture.
    pub sticky_min_priority: u8,
    pub sound: bool,
    /// Applications Gotify dont on ne veut pas de notification.
    pub muted_apps: Vec<u64>,

    /// Silence manuel jusqu'à ce timestamp unix (0 = inactif, MUTE_FOREVER = indéfini).
    pub mute_until: u64,
    pub quiet_enabled: bool,
    /// Minutes depuis minuit (heure locale).
    pub quiet_start: u16,
    pub quiet_end: u16,
    /// Pendant un silence, les priorités >= à ceci s'affichent quand même (11 = jamais).
    pub silence_bypass_priority: u8,

    pub catch_up: bool,
    /// "system" | "light" | "dark"
    pub theme: String,
    /// Afficher les images (icônes d'applis, images jointes) dans la fenêtre.
    pub show_images: bool,
    /// "auto" (langue de Windows) ou code : en, fr, nl, de, es.
    pub language: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            server_url: String::new(),
            token_enc: String::new(),
            token: String::new(),
            accept_invalid_certs: false,
            notifications: true,
            min_priority: 0,
            banner_min_priority: 4,
            sticky_min_priority: 8,
            sound: true,
            muted_apps: Vec::new(),
            mute_until: 0,
            quiet_enabled: false,
            quiet_start: 22 * 60,
            quiet_end: 7 * 60,
            silence_bypass_priority: 8,
            catch_up: true,
            theme: "system".into(),
            show_images: true,
            language: "auto".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Delivery {
    pub popup: bool,
    pub sound: bool,
    pub sticky: bool,
}

impl Config {
    pub fn path() -> PathBuf {
        sys::roaming_dir().join("config.json")
    }

    pub fn is_configured(&self) -> bool {
        !self.server_url.trim().is_empty() && !self.token.trim().is_empty()
    }

    pub fn load() -> Self {
        let mut c: Config = std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        c.token = sys::unprotect(&c.token_enc).unwrap_or_default();
        c
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        self.token_enc = sys::protect(&self.token).unwrap_or_default();
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        sys::write_atomic(&Self::path(), json.as_bytes())
    }

    pub fn mtime() -> Option<SystemTime> {
        std::fs::metadata(Self::path()).and_then(|m| m.modified()).ok()
    }

    /// Champs dont la modification impose une reconnexion.
    pub fn connection_key(&self) -> (String, String, bool) {
        (self.server_url.clone(), self.token.clone(), self.accept_invalid_certs)
    }

    pub fn manual_mute_active(&self, now_unix: u64) -> bool {
        self.mute_until > now_unix
    }

    pub fn quiet_hours_active(&self, local_minutes: u16) -> bool {
        if !self.quiet_enabled || self.quiet_start == self.quiet_end {
            return false;
        }
        let (s, e, t) = (self.quiet_start, self.quiet_end, local_minutes);
        if s < e { t >= s && t < e } else { t >= s || t < e }
    }

    pub fn silenced(&self, now_unix: u64, local_minutes: u16) -> bool {
        self.manual_mute_active(now_unix) || self.quiet_hours_active(local_minutes)
    }

    /// Décide comment (et si) un message doit être notifié.
    pub fn decide(&self, app_id: u64, priority: i64, now_unix: u64, local_minutes: u16) -> Option<Delivery> {
        let p = priority.clamp(0, 10) as u8;
        if !self.notifications || p < self.min_priority || self.muted_apps.contains(&app_id) {
            return None;
        }
        let silenced = self.silenced(now_unix, local_minutes);
        let bypass = p >= self.silence_bypass_priority;
        let popup = p >= self.banner_min_priority && (!silenced || bypass);
        Some(Delivery { popup, sound: self.sound && popup, sticky: popup && p >= self.sticky_min_priority })
    }
}

/// État runtime écrit par le processus de fond, lu par la fenêtre.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub last_id: u64,
    /// "connected" | "connecting" | "unconfigured" | "error"
    pub status: String,
    pub detail: String,
    pub daemon_pid: u32,
    /// Non vide si Windows bloque l'affichage des notifications.
    pub toasts_blocked: String,
}

impl State {
    pub fn path() -> PathBuf {
        sys::local_dir().join("state.json")
    }
    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string(self) {
            let _ = sys::write_atomic(&Self::path(), json.as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_hours_wrap_midnight() {
        let c = Config { quiet_enabled: true, quiet_start: 22 * 60, quiet_end: 7 * 60, ..Default::default() };
        assert!(c.quiet_hours_active(23 * 60));
        assert!(c.quiet_hours_active(0));
        assert!(c.quiet_hours_active(6 * 60 + 59));
        assert!(!c.quiet_hours_active(7 * 60));
        assert!(!c.quiet_hours_active(12 * 60));
        let d = Config { quiet_enabled: true, quiet_start: 13 * 60, quiet_end: 14 * 60, ..Default::default() };
        assert!(d.quiet_hours_active(13 * 60 + 30));
        assert!(!d.quiet_hours_active(14 * 60));
    }

    #[test]
    fn decide_priorities() {
        let c = Config::default();
        assert_eq!(c.decide(1, 2, 0, 600), Some(Delivery { popup: false, sound: false, sticky: false }));
        assert_eq!(c.decide(1, 5, 0, 600), Some(Delivery { popup: true, sound: true, sticky: false }));
        assert_eq!(c.decide(1, 9, 0, 600), Some(Delivery { popup: true, sound: true, sticky: true }));
        let c = Config { min_priority: 3, muted_apps: vec![7], ..Default::default() };
        assert_eq!(c.decide(1, 2, 0, 600), None);
        assert_eq!(c.decide(7, 10, 0, 600), None);
    }

    #[test]
    fn decide_silence_and_bypass() {
        let c = Config { mute_until: MUTE_FOREVER, ..Default::default() };
        assert_eq!(c.decide(1, 5, 100, 600).unwrap().popup, false);
        assert_eq!(c.decide(1, 8, 100, 600).unwrap().popup, true);
        let c = Config { mute_until: 50, ..Default::default() };
        assert!(c.decide(1, 5, 100, 600).unwrap().popup, "silence expiré");
        let c = Config { mute_until: MUTE_FOREVER, silence_bypass_priority: 11, ..Default::default() };
        assert!(!c.decide(1, 10, 100, 600).unwrap().popup);
    }
}
