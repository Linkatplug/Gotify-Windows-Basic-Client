//! Processus de fond : icône de zone de notification + connexion temps réel + toasts.
//! Aucun moteur graphique chargé ici : la fenêtre (egui) vit dans un processus séparé,
//! lancé à la demande et fermé ensuite, pour garder ce processus minuscule.

use std::collections::HashMap;
use std::net::{Shutdown, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::config::{Config, MUTE_FOREVER, State};
use crate::i18n::{self, Lang, Text, t};
use crate::gotify::{self, Client, Message};
use crate::icon::{self, Look};
use crate::notify::{Notifier, Toast};
use crate::sys;

const READ_TIMEOUT: Duration = Duration::from_secs(100); // Gotify pingue toutes les 45 s par défaut
const OPEN_URL: &str = "gotify-lite:open";

/// state.json est modifié par le thread de l'icône et par celui du flux : chaque
/// lecture-modification-écriture se fait sous ce verrou pour ne pas perdre `last_id`.
static STATE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, PartialEq)]
enum Status {
    Unconfigured,
    Connecting,
    Connected(String),
    Error(Text),
}

struct Shared {
    cfg: Mutex<Config>,
    status: Mutex<Status>,
    sock: Mutex<Option<TcpStream>>,
    generation: AtomicU64,
    quit: AtomicBool,
    main_thread: u32,
}

impl Shared {
    fn wake_main(&self) {
        unsafe {
            let _ = PostThreadMessageW(self.main_thread, WM_APP, Default::default(), Default::default());
        }
    }
    fn set_status(&self, s: Status) {
        let mut cur = self.status.lock().unwrap();
        if *cur != s {
            *cur = s;
            drop(cur);
            self.wake_main();
        }
    }
    fn force_reconnect(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Some(s) = self.sock.lock().unwrap().as_ref() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}

pub fn run() {
    let _guard = match sys::single_instance("Local\\GotifyLite.Daemon") {
        Some(h) => h,
        None => {
            // Déjà lancé : on ouvre simplement la fenêtre.
            sys::spawn_ui();
            return;
        }
    };
    sys::log("démarrage");

    let icon_path = sys::local_dir().join("icon.png");
    let _ = std::fs::write(&icon_path, icon::LOGO_PNG);
    sys::register_app(&icon_path);

    let cfg = Config::load();
    i18n::set(&cfg.language);
    let first_run = !cfg.is_configured();
    let shared = Arc::new(Shared {
        cfg: Mutex::new(cfg),
        status: Mutex::new(Status::Connecting),
        sock: Mutex::new(None),
        generation: AtomicU64::new(0),
        quit: AtomicBool::new(false),
        main_thread: unsafe { GetCurrentThreadId() },
    });

    {
        let shared = shared.clone();
        std::thread::Builder::new().name("stream".into()).spawn(move || worker(shared)).ok();
    }
    if first_run {
        sys::spawn_settings();
    }
    tray_loop(shared);
    sys::log("arrêt");
}

// ---------------------------------------------------------------- tray

struct TrayUi {
    tray: TrayIcon,
    status_item: MenuItem,
    unmute: MenuItem,
    notif_toggle: CheckMenuItem,
    texts: Vec<(MenuText, &'static str)>,
    lang: Lang,
    look: Look,
    tooltip: String,
    notifier: Notifier,
    blocked: Option<&'static str>,
    ticks: u32,
}

/// Élément de menu dont le libellé suit la langue choisie.
enum MenuText {
    Item(MenuItem),
    Check(CheckMenuItem),
    Sub(Submenu),
}

impl MenuText {
    fn set(&self, s: &str) {
        match self {
            MenuText::Item(i) => i.set_text(s),
            MenuText::Check(i) => i.set_text(s),
            MenuText::Sub(i) => i.set_text(s),
        }
    }
}

enum Ev {
    Menu(MenuEvent),
    Tray(TrayIconEvent),
}

fn make_icon(look: Look) -> Icon {
    Icon::from_rgba(icon::tray_rgba(look), icon::TRAY_SIZE, icon::TRAY_SIZE).expect("icône")
}

fn tray_loop(shared: Arc<Shared>) {
    let (tx, rx) = mpsc::channel::<Ev>();
    let tid = shared.main_thread;
    let post = move || unsafe {
        let _ = PostThreadMessageW(tid, WM_APP, Default::default(), Default::default());
    };
    {
        let (tx, post) = (tx.clone(), post);
        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            let _ = tx.send(Ev::Menu(e));
            post();
        })));
    }
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        let _ = tx.send(Ev::Tray(e));
        post();
    }));

    let menu = Menu::new();
    // Chaque libellé traduisible est enregistré dans `texts` pour suivre la langue.
    let mut texts: Vec<(MenuText, &'static str)> = Vec::new();
    let mut item = |id: &str, key: &'static str, enabled: bool| {
        let m = MenuItem::with_id(id, t(key), enabled, None);
        texts.push((MenuText::Item(m.clone()), key));
        m
    };
    let open = item("open", k!("Ouvrir Gotify Lite"), true);
    let mute_items = [
        item("mute:30", k!("30 minutes"), true),
        item("mute:60", k!("1 heure"), true),
        item("mute:240", k!("4 heures"), true),
        item("mute:morning", k!("Jusqu'à demain 8 h"), true),
        item("mute:forever", k!("Jusqu'à réactivation"), true),
    ];
    let unmute = item("unmute", k!("Réactiver le son et les bannières"), false);
    let settings = item("settings", k!("Paramètres…"), true);
    let reconnect = item("reconnect", k!("Reconnecter"), true);
    let quit = item("quit", k!("Quitter"), true);
    let status_item = MenuItem::with_id("status", t!("Connexion…"), false, None);
    let toggle_key = k!("Notifications activées");
    let notif_toggle = CheckMenuItem::with_id("toggle", t(toggle_key), true, shared.cfg.lock().unwrap().notifications, None);
    texts.push((MenuText::Check(notif_toggle.clone()), toggle_key));
    let mute_key = k!("Silence");
    let mute = Submenu::with_id("mute", t(mute_key), true);
    for m in &mute_items {
        let _ = mute.append(m);
    }
    texts.push((MenuText::Sub(mute.clone()), mute_key));
    let _ = menu.append_items(&[
        &status_item,
        &PredefinedMenuItem::separator(),
        &open,
        &notif_toggle,
        &mute,
        &unmute,
        &PredefinedMenuItem::separator(),
        &settings,
        &reconnect,
        &quit,
    ]);

    let tray = TrayIconBuilder::new()
        .with_icon(make_icon(Look::Disconnected))
        .with_tooltip(sys::APP_NAME)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .expect("tray");
    let notifier = Notifier::new();
    let blocked = notifier.blocked_reason();
    let mut ui = TrayUi {
        tray,
        status_item,
        unmute,
        notif_toggle,
        texts,
        lang: i18n::current(),
        look: Look::Disconnected,
        tooltip: String::new(),
        notifier,
        blocked,
        ticks: 0,
    };

    let quit_ev = sys::quit_event();
    unsafe { SetTimer(None, 0, 1000, None) };
    let mut cfg_mtime = Config::mtime();
    let mut last_tick = SystemTime::now();
    let mut last_state = State::default();
    refresh_tray(&shared, &mut ui, &mut last_state);

    let mut msg = MSG::default();
    loop {
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        while let Ok(ev) = rx.try_recv() {
            match ev {
                Ev::Tray(TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }) => sys::spawn_ui(),
                Ev::Tray(_) => {}
                Ev::Menu(e) => handle_menu(&shared, e.id.0.as_str()),
            }
        }
        if shared.quit.load(Ordering::SeqCst) {
            break;
        }

        if msg.message == WM_TIMER {
            if quit_ev.is_some_and(sys::quit_requested) {
                break;
            }
            // Sortie de veille : un tick de 1 s qui en a duré 20+ → la connexion est probablement morte.
            let now = SystemTime::now();
            if now.duration_since(last_tick).map(|d| d > Duration::from_secs(20)).unwrap_or(false) {
                sys::log("reprise après veille : reconnexion");
                shared.force_reconnect();
            }
            last_tick = now;
            ui.ticks = ui.ticks.wrapping_add(1);
            if ui.ticks.is_multiple_of(5) {
                ui.blocked = ui.notifier.blocked_reason();
            }

            let m = Config::mtime();
            if m != cfg_mtime {
                cfg_mtime = m;
                let new = Config::load();
                i18n::set(&new.language);
                let mut cur = shared.cfg.lock().unwrap();
                let reconnect = new.connection_key() != cur.connection_key();
                *cur = new;
                drop(cur);
                if reconnect {
                    shared.force_reconnect();
                }
            }
        }
        refresh_tray(&shared, &mut ui, &mut last_state);
    }
    shared.quit.store(true, Ordering::SeqCst);
    shared.force_reconnect();
    let _g = STATE_LOCK.lock().unwrap();
    let mut st = State::load();
    st.status = "stopped".into();
    st.daemon_pid = 0;
    st.save();
}

fn update_cfg(shared: &Shared, f: impl FnOnce(&mut Config)) {
    let mut c = shared.cfg.lock().unwrap();
    // Relire le disque d'abord : la fenêtre a pu modifier d'autres champs.
    let mut fresh = Config::load();
    f(&mut fresh);
    if let Err(e) = fresh.save() {
        sys::log(&format!("save config: {e}"));
    }
    *c = fresh;
}

fn handle_menu(shared: &Shared, id: &str) {
    let now = sys::now_unix();
    match id {
        "open" => sys::spawn_ui(),
        "settings" => sys::spawn_settings(),
        "reconnect" => shared.force_reconnect(),
        "quit" => {
            shared.quit.store(true, Ordering::SeqCst);
            unsafe { PostQuitMessage(0) };
        }
        "toggle" => update_cfg(shared, |c| c.notifications = !c.notifications),
        "unmute" => update_cfg(shared, |c| c.mute_until = 0),
        "mute:forever" => update_cfg(shared, |c| c.mute_until = MUTE_FOREVER),
        "mute:morning" => {
            let m = sys::local_minutes() as u64;
            let until = if m < 8 * 60 { 8 * 60 - m } else { 24 * 60 - m + 8 * 60 };
            update_cfg(shared, |c| c.mute_until = now + until * 60);
        }
        other => {
            if let Some(mins) = other.strip_prefix("mute:").and_then(|s| s.parse::<u64>().ok()) {
                update_cfg(shared, |c| c.mute_until = now + mins * 60);
            }
        }
    }
}

pub fn describe_mute(cfg: &Config) -> Option<String> {
    let now = sys::now_unix();
    if cfg.mute_until == MUTE_FOREVER {
        return Some(t!("Silence activé").into());
    }
    if cfg.mute_until > now {
        let mins = (cfg.mute_until - now).div_ceil(60);
        return Some(if mins >= 60 { tf!("Silence encore {} h {}", mins / 60, format!("{:02}", mins % 60)) } else { tf!("Silence encore {} min", mins) });
    }
    if cfg.quiet_hours_active(sys::local_minutes()) {
        return Some(t!("Heures calmes").into());
    }
    None
}

fn refresh_tray(shared: &Shared, ui: &mut TrayUi, last_state: &mut State) {
    let cfg = shared.cfg.lock().unwrap().clone();
    let status = shared.status.lock().unwrap().clone();
    let mute = describe_mute(&cfg);

    let (status_text, connected) = match &status {
        Status::Unconfigured => (t!("Non configuré — cliquez pour régler").to_string(), false),
        Status::Connecting => (t!("Connexion…").to_string(), false),
        Status::Connected(host) => (tf!("Connecté à {}", host), true),
        Status::Error(e) => (tf!("Déconnecté : {}", e), false),
    };
    let look = if !connected {
        Look::Disconnected
    } else if mute.is_some() || !cfg.notifications || ui.blocked.is_some() {
        Look::Muted
    } else {
        Look::Connected
    };
    if look != ui.look {
        let _ = ui.tray.set_icon(Some(make_icon(look)));
        ui.look = look;
    }
    if ui.lang != i18n::current() {
        ui.lang = i18n::current();
        for (item, key) in &ui.texts {
            item.set(t(key));
        }
        ui.tooltip.clear(); // force la mise à jour du libellé d'état
    }
    let mut tooltip = format!("{}\n{}", sys::APP_NAME, status_text);
    if !cfg.notifications {
        tooltip.push('\n');
        tooltip.push_str(t!("Notifications désactivées"));
    } else if let Some(m) = &mute {
        tooltip.push('\n');
        tooltip.push_str(m);
    }
    if let Some(b) = ui.blocked {
        tooltip.push_str("\n⚠ ");
        tooltip.push_str(t(b));
    }
    let tooltip: String = tooltip.chars().take(127).collect();
    if tooltip != ui.tooltip {
        let _ = ui.tray.set_tooltip(Some(&tooltip));
        ui.status_item.set_text(status_text.chars().take(70).collect::<String>());
        ui.tooltip = tooltip;
    }
    ui.unmute.set_enabled(cfg.manual_mute_active(sys::now_unix()));
    ui.notif_toggle.set_checked(cfg.notifications);

    // Publie l'état pour la fenêtre.
    let (code, detail) = match &status {
        Status::Unconfigured => ("unconfigured", String::new()),
        Status::Connecting => ("connecting", String::new()),
        Status::Connected(h) => ("connected", h.clone()),
        Status::Error(e) => ("error", e.to_string()),
    };
    let _g = STATE_LOCK.lock().unwrap();
    let mut st = State::load();
    st.status = code.into();
    st.detail = detail;
    st.daemon_pid = std::process::id();
    st.toasts_blocked = ui.blocked.unwrap_or_default().to_string();
    if st.status != last_state.status
        || st.detail != last_state.detail
        || st.daemon_pid != last_state.daemon_pid
        || st.toasts_blocked != last_state.toasts_blocked
    {
        st.save();
        *last_state = st;
    }
}

// ---------------------------------------------------------------- flux

struct AppInfo {
    name: String,
    icon: Option<PathBuf>,
}

fn worker(shared: Arc<Shared>) {
    let notifier = Notifier::new();
    let mut backoff = 1u64;
    while !shared.quit.load(Ordering::SeqCst) {
        let cfg = shared.cfg.lock().unwrap().clone();
        let generation = shared.generation.load(Ordering::SeqCst);
        if !cfg.is_configured() {
            shared.set_status(Status::Unconfigured);
            wait(&shared, generation, 3600);
            continue;
        }
        shared.set_status(Status::Connecting);
        let started = Instant::now();
        let result = session(&shared, &cfg, &notifier);
        *shared.sock.lock().unwrap() = None;
        if shared.quit.load(Ordering::SeqCst) {
            break;
        }
        if shared.generation.load(Ordering::SeqCst) != generation {
            backoff = 1;
            continue; // reconnexion demandée : immédiate
        }
        if let Err(e) = &result {
            sys::log(&format!("flux : {e}"));
        }
        shared.set_status(Status::Error(result.err().unwrap_or_else(|| tr!("connexion fermée par le serveur"))));
        if started.elapsed() > Duration::from_secs(60) {
            backoff = 1;
        }
        wait(&shared, generation, backoff);
        backoff = (backoff * 2).min(60);
    }
}

/// Attend `secs` secondes, ou moins si on quitte / si une reconnexion est demandée.
fn wait(shared: &Shared, generation: u64, secs: u64) {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end && !shared.quit.load(Ordering::SeqCst) && shared.generation.load(Ordering::SeqCst) == generation {
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn session(shared: &Shared, cfg: &Config, notifier: &Notifier) -> Result<(), Text> {
    let (mut ws, handle) = gotify::connect_stream(cfg, READ_TIMEOUT)?;
    *shared.sock.lock().unwrap() = Some(handle);
    let client = Client::new(cfg);
    let host = client.base().split("://").nth(1).unwrap_or(client.base()).to_string();
    shared.set_status(Status::Connected(host));
    sys::log("connecté");

    let mut apps = load_apps(&client);
    let mut last_id = State::load().last_id;

    // Rattrapage des messages reçus pendant la déconnexion.
    match client.messages(20, None) {
        Ok(page) => {
            let newest = page.messages.iter().map(|m| m.id).max().unwrap_or(0);
            if last_id == 0 || newest < last_id {
                // Premier lancement (ou base serveur réinitialisée) : on ne rejoue pas l'historique.
                last_id = newest;
            } else if cfg.catch_up {
                let mut missed: Vec<&Message> = page.messages.iter().filter(|m| m.id > last_id).collect();
                missed.sort_by_key(|m| m.id);
                if missed.len() <= 3 {
                    for m in &missed {
                        deliver(shared, notifier, &apps, m);
                    }
                } else {
                    summary(shared, notifier, &missed, page.paging.next.is_some() && missed.len() == page.messages.len());
                }
                last_id = newest.max(last_id);
            } else {
                last_id = newest.max(last_id);
            }
            save_last_id(last_id);
        }
        Err(e) => sys::log(&format!("rattrapage : {e}")),
    }

    loop {
        let msg = ws.read().map_err(|e| match e {
            tungstenite::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut || io.kind() == std::io::ErrorKind::WouldBlock => {
                tr!("plus de nouvelles du serveur (timeout)")
            }
            other => Text::Raw(other.to_string()),
        })?;
        match msg {
            tungstenite::Message::Text(t) => {
                let Ok(m) = serde_json::from_str::<Message>(&t) else { continue };
                if m.id <= last_id {
                    continue;
                }
                if !apps.contains_key(&m.appid) {
                    apps = load_apps(&client);
                }
                deliver(shared, notifier, &apps, &m);
                last_id = m.id;
                save_last_id(last_id);
            }
            tungstenite::Message::Close(_) => return Err(tr!("connexion fermée par le serveur")),
            _ => {}
        }
    }
}

fn save_last_id(id: u64) {
    let _g = STATE_LOCK.lock().unwrap();
    let mut st = State::load();
    if st.last_id != id {
        st.last_id = id;
        st.save();
    }
}

fn load_apps(client: &Client) -> HashMap<u64, AppInfo> {
    let list = client.applications().unwrap_or_else(|e| {
        sys::log(&format!("applications : {e}"));
        Vec::new()
    });
    list.into_iter().map(|a| (a.id, AppInfo { icon: client.app_icon(&a), name: a.name })).collect()
}

fn deliver(shared: &Shared, notifier: &Notifier, apps: &HashMap<u64, AppInfo>, m: &Message) {
    let cfg = shared.cfg.lock().unwrap().clone();
    let Some(delivery) = cfg.decide(m.appid, m.priority(), sys::now_unix(), sys::local_minutes()) else { return };
    let app = apps.get(&m.appid);
    let app_name = app.map(|a| a.name.as_str()).unwrap_or("Gotify");
    let body = if m.is_markdown() { gotify::strip_markdown(&m.message) } else { m.message.clone() };
    let title = m.title.as_deref().filter(|t| !t.trim().is_empty()).unwrap_or(app_name);
    let launch = m.click_url().unwrap_or_else(|| OPEN_URL.to_string());
    notifier.show(&Toast {
        title,
        body: &body,
        app_name,
        icon: app.and_then(|a| a.icon.as_deref()),
        launch: &launch,
        tag: &m.id.to_string(),
        group: &m.appid.to_string(),
        delivery,
    });
}

fn summary(shared: &Shared, notifier: &Notifier, missed: &[&Message], more: bool) {
    let cfg = shared.cfg.lock().unwrap().clone();
    let top = missed.iter().map(|m| m.priority()).max().unwrap_or(0);
    // Un résumé n'est soumis qu'aux seuils globaux, pas au filtre par appli.
    let Some(delivery) = cfg.decide(u64::MAX, top, sys::now_unix(), sys::local_minutes()) else { return };
    let visible: Vec<_> = missed.iter().filter(|m| !cfg.muted_apps.contains(&m.appid)).collect();
    if visible.is_empty() {
        return;
    }
    let lines: Vec<String> = visible
        .iter()
        .rev()
        .take(4)
        .map(|m| format!("• {}", m.title.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| m.message.chars().take(60).collect())))
        .collect();
    let title = tf!("{} messages reçus pendant votre absence", format!("{}{}", visible.len(), if more { "+" } else { "" }));
    notifier.show(&Toast {
        title: &title,
        body: &lines.join("\n"),
        app_name: sys::APP_NAME,
        icon: None,
        launch: OPEN_URL,
        tag: "summary",
        group: "summary",
        delivery: crate::config::Delivery { sticky: false, ..delivery },
    });
}
