//! Icônes générées depuis assets/logo.jpg par build.rs et incluses dans le binaire.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Connected,
    Disconnected,
    Muted,
}

pub const TRAY_SIZE: u32 = 32;
pub const WINDOW_SIZE: u32 = 64;

pub fn tray_rgba(look: Look) -> Vec<u8> {
    match look {
        Look::Connected => include_bytes!(concat!(env!("OUT_DIR"), "/tray_connected.rgba")).to_vec(),
        Look::Disconnected => include_bytes!(concat!(env!("OUT_DIR"), "/tray_disconnected.rgba")).to_vec(),
        Look::Muted => include_bytes!(concat!(env!("OUT_DIR"), "/tray_muted.rgba")).to_vec(),
    }
}

pub fn window_rgba() -> Vec<u8> {
    include_bytes!(concat!(env!("OUT_DIR"), "/window_64.rgba")).to_vec()
}

/// Logo 256 px (PNG), utilisé pour l'identité Windows des notifications.
pub const LOGO_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/logo_256.png"));
