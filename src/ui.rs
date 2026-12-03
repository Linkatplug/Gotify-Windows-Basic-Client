//! Fenêtre (egui) : historique des messages + réglages. Processus séparé, lancé à la demande.

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Color32, RichText};

use crate::config::{Config, MUTE_FOREVER, State};
use crate::gotify::{self, App, Client, Message};
use crate::icon;
use crate::sys;

const PAGE: u32 = 100;

pub fn run(settings: bool) {
    let Some(_guard) = sys::single_instance("Local\\GotifyLite.UI") else {
        focus_existing();
        return;
    };
    let rgba = icon::window_rgba();
    let geom = WindowGeom::load();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(sys::APP_NAME)
        .with_inner_size(geom.map(|g| [g.w, g.h]).unwrap_or([820.0, 600.0]))
        .with_min_inner_size([560.0, 420.0])
        .with_icon(Arc::new(egui::IconData { rgba, width: icon::WINDOW_SIZE, height: icon::WINDOW_SIZE }));
    if let Some(g) = geom {
        if g.on_screen() {
            viewport = viewport.with_position([g.x, g.y]);
        }
        viewport = viewport.with_maximized(g.maximized);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    if let Err(e) = eframe::run_native(sys::APP_NAME, options, Box::new(move |cc| Ok(Box::new(Gui::new(&cc.egui_ctx, settings))))) {
        sys::log(&format!("ui: {e}"));
    }
}

/// Taille/position de la fenêtre, mémorisées entre deux ouvertures (window.json).
#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
struct WindowGeom {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    maximized: bool,
    ppp: f32,
}

impl WindowGeom {
    fn path() -> std::path::PathBuf {
        sys::local_dir().join("window.json")
    }
    fn load() -> Option<Self> {
        let g: Self = serde_json::from_str(&std::fs::read_to_string(Self::path()).ok()?).ok()?;
        (g.w >= 200.0 && g.h >= 150.0).then_some(g)
    }
    fn save(&self) {
        if let Ok(j) = serde_json::to_string(self) {
            let _ = sys::write_atomic(&Self::path(), j.as_bytes());
        }
    }
    /// Évite de rouvrir la fenêtre hors écran (écran débranché…).
    fn on_screen(&self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let (vx, vy, vw, vh) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN) as f32,
                GetSystemMetrics(SM_YVIRTUALSCREEN) as f32,
                GetSystemMetrics(SM_CXVIRTUALSCREEN) as f32,
                GetSystemMetrics(SM_CYVIRTUALSCREEN) as f32,
            )
        };
        let (x, y) = (self.x * self.ppp, self.y * self.ppp);
        x + 80.0 > vx && y >= vy - 10.0 && x + 80.0 < vx + vw && y + 40.0 < vy + vh
    }
}

fn focus_existing() {
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{HSTRING, PCWSTR};
    unsafe {
        if let Ok(h) = FindWindowW(PCWSTR::null(), &HSTRING::from(sys::APP_NAME)) {
            let _ = ShowWindow(h, SW_RESTORE);
            let _ = SetForegroundWindow(h);
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Messages,
    Settings,
}

enum Done {
    Loaded { apps: Vec<App>, messages: Vec<Message>, next: Option<u64>, append: bool },
    Deleted(u64),
    DeletedMany(Option<u64>),
    Test(Result<String, String>),
    Error(String),
    Image(String, Option<egui::ColorImage>),
    Folder(Option<std::path::PathBuf>),
}

enum Img {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

fn decode_image(bytes: &[u8], max: u32) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > max || img.height() > max { img.thumbnail(max, max) } else { img };
    let rgba = img.to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

struct Gui {
    cfg: Config,
    saved: Config,
    cfg_mtime: Option<SystemTime>,
    url_edit: String,
    token_edit: String,
    show_token: bool,
    autostart: bool,
    tab: Tab,

    state: State,
    daemon_running: bool,
    last_poll: Instant,

    apps: Vec<App>,
    messages: Vec<Message>,
    next_since: Option<u64>,
    filter: Option<u64>,
    search: String,
    confirm_delete: bool,
    loading: bool,
    error: Option<String>,
    test: Option<Result<String, String>>,
    testing: bool,

    images: std::collections::HashMap<String, Img>,
    pending_dir: Option<std::path::PathBuf>,
    logo: Option<egui::TextureHandle>,
    geom: Option<WindowGeom>,
    geom_saved: Option<WindowGeom>,
    geom_changed: Instant,
    picking: bool,
    data_msg: Option<Result<String, String>>,

    tx: mpsc::Sender<Done>,
    rx: mpsc::Receiver<Done>,
    ctx: egui::Context,
}

impl Gui {
    fn new(ctx: &egui::Context, settings: bool) -> Self {
        let cfg = Config::load();
        let (tx, rx) = mpsc::channel();
        let mut g = Self {
            url_edit: cfg.server_url.clone(),
            token_edit: cfg.token.clone(),
            show_token: false,
            autostart: sys::autostart_enabled(),
            tab: if cfg.is_configured() && !settings { Tab::Messages } else { Tab::Settings },
            saved: cfg.clone(),
            cfg,
            cfg_mtime: Config::mtime(),
            state: State::load(),
            daemon_running: sys::daemon_running(),
            last_poll: Instant::now(),
            apps: Vec::new(),
            messages: Vec::new(),
            next_since: None,
            filter: None,
            search: String::new(),
            confirm_delete: false,
            loading: false,
            error: None,
            test: None,
            testing: false,
            images: Default::default(),
            pending_dir: None,
            logo: None,
            geom: WindowGeom::load(),
            geom_saved: WindowGeom::load(),
            geom_changed: Instant::now(),
            picking: false,
            data_msg: None,
            tx,
            rx,
            ctx: ctx.clone(),
        };
        crate::i18n::set(&g.cfg.language);
        g.apply_theme();
        install_system_fonts(ctx);
        let mut style = (*ctx.global_style()).clone();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
        ctx.set_global_style(style);
        if g.cfg.is_configured() {
            g.reload(false);
        }
        g
    }

    fn apply_theme(&self) {
        self.ctx.set_theme(match self.cfg.theme.as_str() {
            "light" => egui::ThemePreference::Light,
            "dark" => egui::ThemePreference::Dark,
            _ => egui::ThemePreference::System,
        });
    }

    fn job(&self, f: impl FnOnce(Client) -> Done + Send + 'static) {
        let client = Client::new(&self.cfg);
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(f(client));
            ctx.request_repaint();
        });
    }

    fn reload(&mut self, append: bool) {
        if !self.cfg.is_configured() || self.loading {
            return;
        }
        self.loading = true;
        let since = if append { self.next_since } else { None };
        self.job(move |c| {
            let apps = if append { Ok(Vec::new()) } else { c.applications() };
            match (apps, c.messages(PAGE, since)) {
                (Ok(apps), Ok(p)) => Done::Loaded {
                    apps,
                    next: p.paging.next.as_ref().map(|_| p.paging.since),
                    messages: p.messages,
                    append,
                },
                (Err(e), _) | (_, Err(e)) => Done::Error(e),
            }
        });
    }

    fn poll(&mut self) {
        while let Ok(d) = self.rx.try_recv() {
            match d {
                Done::Loaded { apps, messages, next, append } => {
                    self.loading = false;
                    self.error = None;
                    if append {
                        self.messages.extend(messages);
                    } else {
                        self.apps = apps;
                        self.messages = messages;
                    }
                    self.next_since = next.filter(|&s| s > 0);
                }
                Done::Deleted(id) => self.messages.retain(|m| m.id != id),
                Done::DeletedMany(app) => match app {
                    Some(a) => self.messages.retain(|m| m.appid != a),
                    None => self.messages.clear(),
                },
                Done::Test(r) => {
                    self.testing = false;
                    let ok = r.is_ok();
                    self.test = Some(r);
                    if ok {
                        self.reload(false);
                    }
                }
                Done::Folder(p) => {
                    self.picking = false;
                    self.pending_dir = p;
                    self.data_msg = None;
                }
                Done::Image(key, img) => {
                    let v = match img {
                        Some(ci) => Img::Ready(self.ctx.load_texture(&key, ci, egui::TextureOptions::LINEAR)),
                        None => Img::Failed,
                    };
                    self.images.insert(key, v);
                }
                Done::Error(e) => {
                    self.loading = false;
                    self.error = Some(e);
                }
            }
        }

        // État du service + modifications externes (menu de l'icône) toutes les secondes.
        if self.last_poll.elapsed() >= Duration::from_secs(1) {
            self.last_poll = Instant::now();
            self.state = State::load();
            self.daemon_running = sys::daemon_running();
            let m = Config::mtime();
            if m != self.cfg_mtime {
                self.cfg_mtime = m;
                if self.cfg == self.saved {
                    self.cfg = Config::load();
                    self.saved = self.cfg.clone();
                    self.apply_theme();
                    crate::i18n::set(&self.cfg.language);
                }
            }
        }
        self.ctx.request_repaint_after(Duration::from_secs(1));

        // Sauvegarde automatique des réglages.
        if self.cfg != self.saved {
            if self.cfg.theme != self.saved.theme {
                self.apply_theme();
            }
            if self.cfg.language != self.saved.language {
                crate::i18n::set(&self.cfg.language);
            }
            match self.cfg.save() {
                Ok(()) => {
                    self.saved = self.cfg.clone();
                    self.cfg_mtime = Config::mtime();
                }
                Err(e) => self.error = Some(tf!("Impossible d'enregistrer : {}", e)),
            }
        }
    }

    /// Texture de l'icône d'une appli (chargée en arrière-plan au premier appel).
    fn app_texture(&mut self, id: u64) -> Option<egui::TextureHandle> {
        if !self.cfg.show_images {
            return None;
        }
        let key = format!("app:{id}");
        if !self.images.contains_key(&key) {
            let app = self.apps.iter().find(|a| a.id == id)?.clone();
            self.images.insert(key.clone(), Img::Loading);
            self.job(move |c| {
                let img = c.app_icon(&app).and_then(|p| std::fs::read(p).ok()).and_then(|b| decode_image(&b, 64));
                Done::Image(key, img)
            });
            return None;
        }
        match self.images.get(&key) {
            Some(Img::Ready(t)) => Some(t.clone()),
            _ => None,
        }
    }

    fn url_texture(&mut self, url: &str) -> Option<&Img> {
        if !self.images.contains_key(url) {
            self.images.insert(url.to_string(), Img::Loading);
            let key = url.to_string();
            self.job(move |c| {
                let img = c.fetch_external(&key).ok().and_then(|b| decode_image(&b, 1024));
                Done::Image(key, img)
            });
        }
        self.images.get(url)
    }

    fn app_name(&self, id: u64) -> &str {
        self.apps.iter().find(|a| a.id == id).map(|a| a.name.as_str()).unwrap_or("?")
    }

    // ------------------------------------------------------------ en-tête

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let logo = self.logo.get_or_insert_with(|| {
                let img = egui::ColorImage::from_rgba_unmultiplied([icon::WINDOW_SIZE as usize; 2], &icon::window_rgba());
                ui.ctx().load_texture("logo", img, egui::TextureOptions::LINEAR)
            });
            ui.add(egui::Image::from_texture(&*logo).fit_to_exact_size(egui::vec2(26.0, 26.0)));
            ui.heading(RichText::new("Gotify Lite").strong());
            ui.add_space(12.0);
            ui.selectable_value(&mut self.tab, Tab::Messages, t!("Messages"));
            ui.selectable_value(&mut self.tab, Tab::Settings, t!("Paramètres"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (dot, text) = if !self.daemon_running {
                    (Color32::from_rgb(200, 60, 60), t!("Service arrêté").to_string())
                } else {
                    match self.state.status.as_str() {
                        "connected" => (Color32::from_rgb(40, 170, 90), tf!("Connecté · {}", self.state.detail)),
                        "connecting" => (Color32::from_rgb(220, 160, 30), t!("Connexion…").into()),
                        "unconfigured" => (Color32::GRAY, t!("Non configuré").into()),
                        _ => (Color32::from_rgb(200, 60, 60), t!("Déconnecté").into()),
                    }
                };
                if !self.daemon_running && ui.button(t!("Démarrer")).clicked() {
                    sys::spawn_daemon();
                }
                let r = ui.label(text);
                if self.state.status == "error" && !self.state.detail.is_empty() {
                    r.on_hover_text(&self.state.detail);
                }
                ui.colored_label(dot, "●");
                if let Some(m) = crate::daemon::describe_mute(&self.cfg) {
                    ui.separator();
                    ui.colored_label(Color32::from_rgb(220, 130, 40), format!("🔕 {m}"));
                }
            });
        });
    }

    // ------------------------------------------------------------ messages

    fn messages_tab(&mut self, ui: &mut egui::Ui) {
        if !self.cfg.is_configured() {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(t!("Aucun serveur configuré."));
                if ui.button(t!("Configurer le serveur")).clicked() {
                    self.tab = Tab::Settings;
                }
            });
            return;
        }

        egui::Panel::left("apps").resizable(false).exact_size(180.0).show(ui, |ui| {
            ui.add_space(6.0);
            let total = self.messages.len();
            if ui.selectable_label(self.filter.is_none(), tf!("Toutes  ({})", total)).clicked() {
                self.filter = None;
                self.confirm_delete = false;
            }
            ui.separator();
            let apps: Vec<(u64, String)> = self.apps.iter().map(|a| (a.id, a.name.clone())).collect();
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (id, name) in apps {
                    let n = self.messages.iter().filter(|m| m.appid == id).count();
                    let muted = self.cfg.muted_apps.contains(&id);
                    let label = format!("{}{}  ({n})", if muted { "🔕 " } else { "" }, name);
                    let r = match self.app_texture(id) {
                        Some(t) => ui.selectable_label(
                            self.filter == Some(id),
                            (egui::Image::from_texture(&t).fit_to_exact_size(egui::vec2(18.0, 18.0)).corner_radius(4), label),
                        ),
                        None => ui.selectable_label(self.filter == Some(id), label),
                    };
                    if r.clicked() {
                        self.filter = Some(id);
                        self.confirm_delete = false;
                    }
                    r.context_menu(|ui| {
                        let txt = if muted { t!("Réactiver les notifications") } else { t!("Couper les notifications") };
                        if ui.button(txt).clicked() {
                            if muted {
                                self.cfg.muted_apps.retain(|a| *a != id);
                            } else {
                                self.cfg.muted_apps.push(id);
                            }
                            ui.close();
                        }
                    });
                }
            });
        });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(t!("🔍 Rechercher…")).desired_width(220.0));
                if ui.add_enabled(!self.loading, egui::Button::new(t!("⟳ Actualiser"))).clicked() {
                    self.reload(false);
                }
                if self.loading {
                    ui.spinner();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let what = match self.filter {
                        Some(a) => tf!("les messages de {}", self.app_name(a)),
                        None => t!("tous les messages").into(),
                    };
                    if self.confirm_delete {
                        if ui.button(t!("Annuler")).clicked() {
                            self.confirm_delete = false;
                        }
                        if ui.button(RichText::new(t!("Supprimer")).color(Color32::from_rgb(220, 70, 70))).clicked() {
                            self.confirm_delete = false;
                            let app = self.filter;
                            self.job(move |c| match app {
                                Some(a) => c.delete_app_messages(a).map(|_| Done::DeletedMany(Some(a))).unwrap_or_else(Done::Error),
                                None => c.delete_all().map(|_| Done::DeletedMany(None)).unwrap_or_else(Done::Error),
                            });
                        }
                        ui.label(tf!("Supprimer {} du serveur ?", what));
                    } else if ui.button(t!("🗑 Tout supprimer")).on_hover_text(tf!("Supprime {} du serveur", what)).clicked() {
                        self.confirm_delete = true;
                    }
                });
            });
            if let Some(e) = &self.error {
                ui.colored_label(Color32::from_rgb(220, 70, 70), format!("⚠ {e}"));
            }
            ui.separator();

            let q = self.search.to_lowercase();
            let list: Vec<Message> = self
                .messages
                .iter()
                .filter(|m| self.filter.is_none_or(|a| m.appid == a))
                .filter(|m| {
                    q.is_empty()
                        || m.message.to_lowercase().contains(&q)
                        || m.title.as_deref().unwrap_or("").to_lowercase().contains(&q)
                })
                .cloned()
                .collect();

            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                if list.is_empty() && !self.loading {
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| ui.weak(t!("Aucun message")));
                }
                for m in &list {
                    self.message_card(ui, m);
                }
                if self.next_since.is_some() && self.search.is_empty() {
                    ui.vertical_centered(|ui| {
                        if ui.add_enabled(!self.loading, egui::Button::new(t!("Charger plus"))).clicked() {
                            self.reload(true);
                        }
                    });
                }
            });
        });
    }

    fn message_card(&mut self, ui: &mut egui::Ui, m: &Message) {
        let p = m.priority();
        let accent = match p {
            8.. => Color32::from_rgb(220, 70, 70),
            4..=7 => Color32::from_rgb(230, 150, 40),
            1..=3 => Color32::from_rgb(70, 140, 220),
            _ => Color32::GRAY,
        };
        egui::Frame::group(ui.style()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.colored_label(accent, "▍");
                if let Some(t) = self.app_texture(m.appid) {
                    ui.add(egui::Image::from_texture(&t).fit_to_exact_size(egui::vec2(22.0, 22.0)).corner_radius(5));
                }
                ui.label(RichText::new(self.app_name(m.appid).to_string()).strong());
                ui.label(RichText::new(format!("P{p}")).small().color(accent)).on_hover_text(t!("Priorité"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("🗑").on_hover_text(t!("Supprimer du serveur")).clicked() {
                        let id = m.id;
                        self.job(move |c| c.delete_message(id).map(|_| Done::Deleted(id)).unwrap_or_else(Done::Error));
                    }
                    if let Some(url) = m.click_url()
                        && ui.small_button("🔗").on_hover_text(&url).clicked() {
                            sys::open_url(&url);
                        }
                    ui.weak(sys::relative_time(&m.date)).on_hover_text(&m.date);
                });
            });
            if let Some(t) = m.title.as_deref().filter(|t| !t.is_empty()) {
                ui.label(RichText::new(t).strong().size(15.0));
            }
            let body = if m.is_markdown() { gotify::strip_markdown(&m.message) } else { m.message.clone() };
            ui.add(egui::Label::new(body).selectable(true).wrap());
            if self.cfg.show_images
                && let Some(url) = m.big_image_url()
            {
                match self.url_texture(&url) {
                    Some(Img::Ready(t)) => {
                        let t = t.clone();
                        ui.add_space(4.0);
                        let r = ui.add(
                            egui::Image::from_texture(&t)
                                .max_width(ui.available_width().min(520.0))
                                .max_height(360.0)
                                .corner_radius(6)
                                .sense(egui::Sense::click()),
                        );
                        if r.on_hover_text(t!("Ouvrir l'image")).clicked() {
                            sys::open_url(&url);
                        }
                    }
                    Some(Img::Loading) => {
                        ui.spinner();
                    }
                    _ => {
                        if ui.link(t!("🖼 Image jointe (non chargée)")).clicked() {
                            sys::open_url(&url);
                        }
                    }
                }
            }
        });
        ui.add_space(4.0);
    }

    // ------------------------------------------------------------ réglages

    fn settings_tab(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(640.0);
                section(ui, t!("Serveur"));
                egui::Grid::new("srv").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label(t!("URL"));
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.url_edit).hint_text(t!("https://gotify.exemple.fr")).desired_width(320.0));
                        if ui.small_button(t!("📋 Coller")).on_hover_text(t!("Coller depuis le presse-papiers")).clicked() {
                            if let Some(t) = sys::clipboard_text() {
                                self.url_edit = t;
                            }
                        }
                    });
                    ui.end_row();
                    ui.label(t!("Token client"));
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.token_edit).password(!self.show_token).desired_width(320.0));
                        if ui.small_button(t!("📋 Coller")).on_hover_text(t!("Coller depuis le presse-papiers")).clicked() {
                            if let Some(t) = sys::clipboard_text() {
                                self.token_edit = t;
                            }
                        }
                        if ui.small_button(if self.show_token { "🙈" } else { "👁" }).clicked() {
                            self.show_token = !self.show_token;
                        }
                    });
                    ui.end_row();
                });
                ui.weak(t!("Dans l'interface web Gotify : Clients → Créer un client, puis copiez son token (pas un token d'application)."));
                ui.horizontal(|ui| {
                    let changed = gotify::normalize_url(&self.url_edit) != self.cfg.server_url || self.token_edit.trim() != self.cfg.token;
                    if ui.add_enabled(!self.testing, egui::Button::new(if changed { t!("Enregistrer et connecter") } else { t!("Tester la connexion") })).clicked() {
                        self.cfg.server_url = gotify::normalize_url(&self.url_edit);
                        self.url_edit = self.cfg.server_url.clone();
                        self.cfg.token = self.token_edit.trim().to_string();
                        self.testing = true;
                        self.test = None;
                        self.job(|c| {
                            Done::Test(c.version().and_then(|v| c.current_user().map(|u| tf!("Connecté en tant que « {} » — Gotify {}", u.name, v.version))))
                        });
                    }
                    if self.testing {
                        ui.spinner();
                    }
                });
                match &self.test {
                    Some(Ok(s)) => {
                        ui.colored_label(Color32::from_rgb(40, 170, 90), format!("✔ {s}"));
                    }
                    Some(Err(e)) => {
                        ui.colored_label(Color32::from_rgb(220, 70, 70), format!("✖ {e}"));
                    }
                    None => {}
                }
                ui.checkbox(&mut self.cfg.accept_invalid_certs, t!("Accepter les certificats non valides (auto-signés)"))
                    .on_hover_text(t!("À éviter : préférez installer votre autorité de certification dans Windows."));

                section(ui, t!("Notifications"));
                ui.checkbox(&mut self.cfg.notifications, t!("Afficher les notifications Windows"));
                ui.add_enabled_ui(self.cfg.notifications, |ui| {
                    ui.checkbox(&mut self.cfg.sound, t!("Jouer un son"));
                    egui::Grid::new("prio").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                        ui.label(t!("Ignorer en dessous de la priorité"));
                        ui.add(egui::Slider::new(&mut self.cfg.min_priority, 0..=10));
                        ui.end_row();
                        ui.label(t!("Bannière à partir de la priorité"))
                            .on_hover_text(t!("En dessous : discret, directement dans le centre de notifications."));
                        ui.add(egui::Slider::new(&mut self.cfg.banner_min_priority, 0..=10));
                        ui.end_row();
                        ui.label(t!("Reste affichée à partir de la priorité"))
                            .on_hover_text(t!("La notification reste à l'écran jusqu'à ce que vous la fermiez."));
                        ui.add(egui::Slider::new(&mut self.cfg.sticky_min_priority, 0..=11).custom_formatter(|v, _| if v > 10.0 { t!("jamais").to_string() } else { format!("{v}") }));
                        ui.end_row();
                    });
                    ui.checkbox(&mut self.cfg.catch_up, t!("Afficher les messages manqués à la reconnexion"));
                    if !self.apps.is_empty() {
                        ui.collapsing(t!("Notifications par application"), |ui| {
                            for a in &self.apps {
                                let mut on = !self.cfg.muted_apps.contains(&a.id);
                                if ui.checkbox(&mut on, &a.name).changed() {
                                    if on {
                                        self.cfg.muted_apps.retain(|x| *x != a.id);
                                    } else {
                                        self.cfg.muted_apps.push(a.id);
                                    }
                                }
                            }
                        });
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button(t!("🔔 Envoyer une notification de test")).clicked() {
                        send_test_toast(self.cfg.sound);
                    }
                    if ui.button(t!("Paramètres de notification Windows…")).on_hover_text(t!("Style des bannières, écran de verrouillage, Ne pas déranger…")).clicked() {
                        sys::open_url("ms-settings:notifications");
                    }
                });
                ui.weak(t!("Gotify Lite n'apparaît dans les paramètres Windows qu'après sa première notification."));

                section(ui, t!("Silence"));
                ui.horizontal_wrapped(|ui| {
                    let now = sys::now_unix();
                    for (label, mins) in [("30 min", 30u64), ("1 h", 60), ("4 h", 240), ("8 h", 480)] {
                        if ui.button(label).clicked() {
                            self.cfg.mute_until = now + mins * 60;
                        }
                    }
                    if ui.button(t!("Indéfiniment")).clicked() {
                        self.cfg.mute_until = MUTE_FOREVER;
                    }
                    if ui.add_enabled(self.cfg.manual_mute_active(now), egui::Button::new(t!("Réactiver"))).clicked() {
                        self.cfg.mute_until = 0;
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.cfg.quiet_enabled, t!("Heures calmes chaque jour de"));
                    ui.add_enabled_ui(self.cfg.quiet_enabled, |ui| {
                        time_edit(ui, &mut self.cfg.quiet_start);
                        ui.label(t!("à"));
                        time_edit(ui, &mut self.cfg.quiet_end);
                    });
                });
                ui.horizontal(|ui| {
                    ui.label(t!("Pendant un silence, laisser passer à partir de la priorité"));
                    ui.add(egui::Slider::new(&mut self.cfg.silence_bypass_priority, 0..=11).custom_formatter(|v, _| if v > 10.0 { t!("jamais").to_string() } else { format!("{v}") }));
                });
                ui.weak(t!("En silence, les messages arrivent quand même dans le centre de notifications, sans son ni bannière."));

                section(ui, t!("Général"));
                if ui.checkbox(&mut self.autostart, t!("Lancer au démarrage de Windows")).changed() {
                    sys::set_autostart(self.autostart);
                    self.autostart = sys::autostart_enabled();
                }
                ui.checkbox(&mut self.cfg.show_images, t!("Afficher les images (icônes des applications, images jointes)"));
                ui.horizontal(|ui| {
                    ui.label(t!("Thème"));
                    ui.selectable_value(&mut self.cfg.theme, "system".to_string(), t!("Système"));
                    ui.selectable_value(&mut self.cfg.theme, "light".to_string(), t!("☀ Clair"));
                    ui.selectable_value(&mut self.cfg.theme, "dark".to_string(), t!("🌙 Sombre"));
                });
                ui.horizontal(|ui| {
                    ui.label(t!("Langue"));
                    let current = if self.cfg.language == "auto" {
                        t!("Automatique (Windows)").to_string()
                    } else {
                        crate::i18n::LANGUAGES.iter().find(|(c, _)| *c == self.cfg.language).map(|(_, n)| n.to_string()).unwrap_or_default()
                    };
                    egui::ComboBox::from_id_salt("lang").selected_text(current).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.cfg.language, "auto".to_string(), t!("Automatique (Windows)"));
                        for (code, name) in crate::i18n::LANGUAGES {
                            ui.selectable_value(&mut self.cfg.language, code.to_string(), name);
                        }
                    });
                });
                if self.daemon_running && ui.button(t!("Arrêter le service de fond")).clicked() {
                    sys::stop_daemon();
                }
                self.data_section(ui);
                ui.add_space(8.0);
                ui.weak(tf!("Gotify Lite {} · réglages enregistrés automatiquement", env!("CARGO_PKG_VERSION")));
            });
        });
    }
}

/// Utilise les polices de Windows (Segoe UI + symboles/emoji) : rendu natif, binaire inchangé.
fn install_system_fonts(ctx: &egui::Context) {
    let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into()).join("Fonts");
    let mut fonts = egui::FontDefinitions::default();
    let mut added = Vec::new();
    for (name, file) in [("segoe", "segoeui.ttf"), ("segoe-sym", "seguisym.ttf"), ("segoe-emoji", "seguiemj.ttf")] {
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
            added.push(name.to_string());
        }
    }
    if added.is_empty() {
        return;
    }
    let prop = fonts.families.entry(egui::FontFamily::Proportional).or_default();
    if added[0] == "segoe" {
        prop.insert(0, "segoe".into());
    }
    prop.extend(added.iter().filter(|n| *n != "segoe").cloned());
    let mono = fonts.families.entry(egui::FontFamily::Monospace).or_default();
    mono.extend(added.iter().filter(|n| *n != "segoe").cloned());
    ctx.set_fonts(fonts);
}

impl Gui {
    fn data_section(&mut self, ui: &mut egui::Ui) {
        section(ui, t!("Dossier des données"));
        let custom = sys::custom_data_dir();
        let current = sys::local_dir();
        ui.horizontal_wrapped(|ui| {
            ui.label(t!("Emplacement :"));
            ui.monospace(current.display().to_string());
            if custom.is_none() {
                ui.weak(t!("(par défaut)"));
            }
        });
        ui.horizontal(|ui| {
            if ui.button(t!("📂 Ouvrir")).clicked() {
                sys::open_url(&current.display().to_string());
            }
            if ui.add_enabled(!self.picking, egui::Button::new(t!("Changer…"))).clicked() {
                self.picking = true;
                let (tx, ctx, start) = (self.tx.clone(), self.ctx.clone(), current.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(Done::Folder(sys::pick_folder(&start)));
                    ctx.request_repaint();
                });
            }
            if custom.is_some() && ui.button(t!("Revenir à l'emplacement par défaut")).clicked() {
                self.data_msg = Some(sys::migrate_data(None).map(|p| tf!("Données déplacées vers {}", p.display())));
            }
        });
        if let Some(target) = self.pending_dir.clone() {
            // Un sous-dossier dédié évite de mélanger nos fichiers avec d'autres.
            let target = if target.file_name().is_some_and(|n| n.eq_ignore_ascii_case("GotifyLite")) { target } else { target.join("GotifyLite") };
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.label(tf!("Déplacer les réglages, l'historique local et les icônes vers :\n{}", target.display()));
                ui.horizontal(|ui| {
                    if ui.button(t!("Déplacer les données")).clicked() {
                        self.data_msg = Some(sys::migrate_data(Some(target.clone())).map(|p| tf!("Données déplacées vers {}", p.display())));
                        self.pending_dir = None;
                        self.cfg_mtime = Config::mtime();
                    }
                    if ui.button(t!("Annuler")).clicked() {
                        self.pending_dir = None;
                    }
                });
            });
        }
        match &self.data_msg {
            Some(Ok(m)) => {
                ui.colored_label(Color32::from_rgb(40, 170, 90), format!("✔ {m}"));
            }
            Some(Err(e)) => {
                ui.colored_label(Color32::from_rgb(220, 70, 70), format!("✖ {e}"));
            }
            None => {}
        }
        ui.weak(t!("Le token reste chiffré pour votre session Windows : il n'est utilisable que par votre compte."));
    }
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(14.0);
    ui.label(RichText::new(title).strong().size(16.0));
    ui.separator();
}

fn time_edit(ui: &mut egui::Ui, minutes: &mut u16) {
    let mut h = *minutes / 60;
    let mut m = *minutes % 60;
    ui.add(egui::DragValue::new(&mut h).range(0..=23).custom_formatter(|v, _| format!("{v:02}")));
    ui.label(":");
    ui.add(egui::DragValue::new(&mut m).range(0..=59).speed(0.5).custom_formatter(|v, _| format!("{v:02}")));
    *minutes = h * 60 + m;
}

impl Gui {
    fn track_window(&mut self, ctx: &egui::Context) {
        let (info_rect, inner, maximized, minimized, ppp, closing) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.maximized.unwrap_or(false), v.minimized.unwrap_or(false), v.native_pixels_per_point.unwrap_or(1.0), v.close_requested())
        });
        if !minimized
            && let (Some(outer), Some(inner)) = (info_rect, inner)
        {
            let mut g = self.geom.unwrap_or(WindowGeom { x: outer.min.x, y: outer.min.y, w: inner.width(), h: inner.height(), maximized, ppp });
            g.maximized = maximized;
            if !maximized {
                // On garde la taille « normale » pendant qu'elle est maximisée.
                g = WindowGeom { x: outer.min.x, y: outer.min.y, w: inner.width(), h: inner.height(), maximized, ppp };
            }
            if Some(g) != self.geom {
                self.geom = Some(g);
                self.geom_changed = Instant::now();
            }
        }
        let quiet = self.geom_changed.elapsed() > Duration::from_millis(800);
        if self.geom != self.geom_saved && (quiet || closing) {
            if let Some(g) = self.geom {
                g.save();
            }
            self.geom_saved = self.geom;
        }
    }
}

impl eframe::App for Gui {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(g) = self.geom {
            g.save();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.track_window(&ctx);
        self.poll();
        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(6.0);
            self.header(ui);
            ui.add_space(4.0);
            if self.daemon_running && !self.state.toasts_blocked.is_empty() {
                egui::Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(230, 150, 40, 40))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(tf!("⚠ {} : aucune bannière ne peut s'afficher.", crate::i18n::t(&self.state.toasts_blocked)));
                            if ui.button(t!("Ouvrir les paramètres Windows")).clicked() {
                                sys::open_url("ms-settings:notifications");
                            }
                        });
                    });
                ui.add_space(4.0);
            }
        });
        match self.tab {
            Tab::Messages => self.messages_tab(ui),
            Tab::Settings => self.settings_tab(ui),
        }
    }
}

fn send_test_toast(sound: bool) {
    let icon = sys::local_dir().join("icon.png");
    sys::register_app(&icon);
    crate::notify::Notifier::new().show(&crate::notify::Toast {
        title: t!("Notification de test"),
        body: t!("Gotify Lite fonctionne : les messages de votre serveur s'afficheront ainsi."),
        app_name: sys::APP_NAME,
        icon: icon.exists().then_some(icon.as_path()),
        launch: "gotify-lite:open",
        tag: "test",
        group: "test",
        delivery: crate::config::Delivery { popup: true, sound, sticky: false },
    });
}
