#![windows_subsystem = "windows"]
//! Gotify Lite — client Gotify léger pour Windows.
//!
//! Sans argument : processus de fond (icône + notifications).
//! `--ui` : fenêtre messages/réglages (processus séparé, fermé après usage).

mod config;
#[macro_use]
mod i18n;
mod daemon;
mod gotify;
mod icon;
mod notify;
mod sys;
mod ui;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--settings") {
        ui::run(true);
    } else if args.iter().any(|a| a == "--ui" || a.starts_with("gotify-lite:")) {
        ui::run(false);
    } else {
        daemon::run();
    }
}
