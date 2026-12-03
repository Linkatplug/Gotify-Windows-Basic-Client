<p align="center">
  <img src="docs/logo.png" width="120" alt="Gotify Lite">
</p>

<h1 align="center">Gotify Lite</h1>

<p align="center"><b>English</b> · <a href="README.fr.md">Français</a></p>

<p align="center">
  A lightweight <a href="https://gotify.net">Gotify</a> client for Windows 10/11: system tray icon,
  <b>native</b> Windows notifications, message history, do-not-disturb, light/dark theme.
</p>

<p align="center">
  <a href="https://github.com/Linkatplug/Gotify-Windows-Basic-Client/releases/latest"><b>⬇ Download gotify-lite.exe</b></a>
</p>

A single ~6 MB `.exe`, **no installer and no runtime** (no .NET, no Python).
Available in English, French, Dutch, German and Spanish.

| Messages | Settings |
|---|---|
| ![Messages](docs/ui_messages.png) | ![Settings](docs/ui_settings.png) |

## Lightweight

| | Measured memory |
|---|---|
| Background service (tray icon + real-time connection) | **≈ 7 MB**, ~0% CPU when idle |
| Messages/settings window | ≈ 130 MB, **only while it is open** |

The window runs in a separate process, started when you click the tray icon and released as soon as you close it.
The background service doesn't load any graphics engine.

## Features

**Receiving**
- Real-time over WebSocket, automatic reconnection (1 s → 60 s backoff) and after waking from sleep.
- Messages missed while offline are notified on reconnect (summarized when there are more than 3).

**Native Windows notifications**
- Notification center, *Do not disturb*, per-app settings in *Settings → System → Notifications → Gotify Lite*.
- Shows the originating Gotify application's icon; clicking opens `client::notification.click.url` (http/https) or the window.
- Priorities: ignore below *N*, banner from *N* (otherwise silently in the notification center),
  stays on screen from *N*.
- "Send a test notification" button.

**Do not disturb**
- 30 min / 1 h / 4 h / until 8 AM tomorrow / indefinitely, from the tray menu or the settings.
- Daily quiet hours, plus a priority threshold that still gets through while muted.
- Mute a specific Gotify application (right-click it in the list, or in the settings).
- The tray icon reflects the state: colored = connected, grey = disconnected, orange badge = muted.

**Window**
- History: search, filter by application, delete a message, an application's messages or everything (on the server).
- Application icons and attached images (`client::notification.bigImageUrl`), can be turned off.
- Language: follows Windows by default, can be changed in *Settings → General*.
- System / Light / Dark theme; size, position and maximized state are remembered.
- Paste (Ctrl+V or 📋 button) the URL and the token.

**System**
- Start with Windows (no admin rights needed).
- Movable data folder, with automatic migration of existing files.
- Token encrypted with DPAPI (only usable by your Windows account).
- Native Windows TLS (SChannel): certificate authorities installed in Windows are trusted.
- Warns when Windows is blocking notifications, with a button to the right setting.

## Getting started

1. Download [`gotify-lite.exe`](https://github.com/Linkatplug/Gotify-Windows-Basic-Client/releases/latest)
   and put it wherever you like (e.g. `%LOCALAPPDATA%\Programs\GotifyLite\`).
   The executable isn't code-signed: on first launch, Windows SmartScreen may ask you to click
   *More info → Run anyway*.
2. Run it: the settings window opens.
3. In the Gotify web UI: **Clients → Create client**, then copy its token (a *client* token, not an *application* token).
4. Paste the URL and the token, then click **Save and connect**. Check *Start with Windows* if you want.

Left-click the tray icon: window. Right-click: do not disturb, enable/disable, settings, reconnect, quit.

### Data

By default: `%APPDATA%\GotifyLite\config.json` (settings) and `%LOCALAPPDATA%\GotifyLite\`
(state, icons, log, window). A custom folder (*Settings → Data folder*) keeps everything in one place.

### Uninstall

Uncheck *Start with Windows*, quit from the tray icon, then delete the executable and the data folder.

## Building

Requirements: [Rust](https://rustup.rs) (stable, MSVC target).

```powershell
cargo build --release   # target\release\gotify-lite.exe
cargo test
```

Every pushed `v*` tag triggers the GitHub Action that builds the executable and publishes it in a release.

### Translations

Strings live in `src/i18n.rs`: the French text is the key, followed by its English, Dutch, German and Spanish
translations. `cargo test` checks that every string used in the code is translated and that `{}` placeholders match.
Corrections and new languages are welcome.

## Architecture

| File | Role |
|---|---|
| `src/daemon.rs` | Tray icon, menu, Win32 loop, WebSocket thread, catch-up |
| `src/ui.rs` | egui window (messages + settings) |
| `src/gotify.rs` | REST API (ureq) + WebSocket stream (tungstenite) |
| `src/notify.rs` | WinRT toast notifications |
| `src/config.rs` | Settings + delivery rules (`Config::decide`) |
| `src/i18n.rs` | Translations (fr, en, nl, de, es) and language detection |
| `src/sys.rs` | Registry, DPAPI, data folder, single instance, dates |
| `src/icon.rs` | Icons embedded in the binary |
| `build.rs` | Generates the icons (tray, window, .ico) from `assets/logo.jpg` |

## History

Version 1 (C# / WPF) is still available in the git history and the older releases.
Version 2 is a complete rewrite in Rust.

## License

MIT
