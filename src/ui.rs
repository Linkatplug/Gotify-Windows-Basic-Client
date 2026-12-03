//! Fenêtre (egui) : historique des messages + réglages. Processus séparé, lancé à la demande.

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{self, Color32, RichText};

use crate::config::{Config, MUTE_FOREVER, State};
use crate::gotify::{self, App, Client, Message};
use crate::icon::{self, Look};
use crate::sys;

const PAGE: u32 = 100;

pub fn run(settings: bool) {
    let Some(_guard) = sys::single_instance("Local\\GotifyLite.UI") else {
        focus_existing();
        return;
    };
    let rgba = icon::render(64, Look::Connected);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(sys::APP_NAME)
            .with_inner_size([820.0, 600.0])
            .with_min_inner_size([560.0, 420.0])
            .with_icon(Arc::new(egui::IconData { rgba, width: 64, height: 64 })),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native(sys::APP_NAME, options, Box::new(move |cc| Ok(Box::new(Gui::new(&cc.egui_ctx, settings))))) {
        sys::log(&format!("ui: {e}"));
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
            tx,
            rx,
            ctx: ctx.clone(),
        };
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
                }
            }
        }
        self.ctx.request_repaint_after(Duration::from_secs(1));

        // Sauvegarde automatique des réglages.
        if self.cfg != self.saved {
            if self.cfg.theme != self.saved.theme {
                self.apply_theme();
            }
            match self.cfg.save() {
                Ok(()) => {
                    self.saved = self.cfg.clone();
                    self.cfg_mtime = Config::mtime();
                }
                Err(e) => self.error = Some(format!("Impossible d'enregistrer : {e}")),
            }
        }
    }

    fn app_name(&self, id: u64) -> &str {
        self.apps.iter().find(|a| a.id == id).map(|a| a.name.as_str()).unwrap_or("?")
    }

    // ------------------------------------------------------------ en-tête

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading(RichText::new("🔔 Gotify Lite").strong());
            ui.add_space(12.0);
            ui.selectable_value(&mut self.tab, Tab::Messages, "Messages");
            ui.selectable_value(&mut self.tab, Tab::Settings, "Paramètres");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (dot, text) = if !self.daemon_running {
                    (Color32::from_rgb(200, 60, 60), "Service arrêté".to_string())
                } else {
                    match self.state.status.as_str() {
                        "connected" => (Color32::from_rgb(40, 170, 90), format!("Connecté · {}", self.state.detail)),
                        "connecting" => (Color32::from_rgb(220, 160, 30), "Connexion…".into()),
                        "unconfigured" => (Color32::GRAY, "Non configuré".into()),
                        _ => (Color32::from_rgb(200, 60, 60), "Déconnecté".into()),
                    }
                };
                if !self.daemon_running && ui.button("Démarrer").clicked() {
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
                ui.label("Aucun serveur configuré.");
                if ui.button("Configurer le serveur").clicked() {
                    self.tab = Tab::Settings;
                }
            });
            return;
        }

        egui::Panel::left("apps").resizable(false).exact_size(180.0).show(ui, |ui| {
            ui.add_space(6.0);
            let total = self.messages.len();
            if ui.selectable_label(self.filter.is_none(), format!("Toutes  ({total})")).clicked() {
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
                    let r = ui.selectable_label(self.filter == Some(id), label);
                    if r.clicked() {
                        self.filter = Some(id);
                        self.confirm_delete = false;
                    }
                    r.context_menu(|ui| {
                        let txt = if muted { "Réactiver les notifications" } else { "Couper les notifications" };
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
                ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("🔍 Rechercher…").desired_width(220.0));
                if ui.add_enabled(!self.loading, egui::Button::new("⟳ Actualiser")).clicked() {
                    self.reload(false);
                }
                if self.loading {
                    ui.spinner();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let what = match self.filter {
                        Some(a) => format!("les messages de {}", self.app_name(a)),
                        None => "tous les messages".into(),
                    };
                    if self.confirm_delete {
                        if ui.button("Annuler").clicked() {
                            self.confirm_delete = false;
                        }
                        if ui.button(RichText::new("Supprimer").color(Color32::from_rgb(220, 70, 70))).clicked() {
                            self.confirm_delete = false;
                            let app = self.filter;
                            self.job(move |c| match app {
                                Some(a) => c.delete_app_messages(a).map(|_| Done::DeletedMany(Some(a))).unwrap_or_else(Done::Error),
                                None => c.delete_all().map(|_| Done::DeletedMany(None)).unwrap_or_else(Done::Error),
                            });
                        }
                        ui.label(format!("Supprimer {what} du serveur ?"));
                    } else if ui.button("🗑 Tout supprimer").on_hover_text(format!("Supprime {what} du serveur")).clicked() {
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
                    ui.vertical_centered(|ui| ui.weak("Aucun message"));
                }
                for m in &list {
                    self.message_card(ui, m);
                }
                if self.next_since.is_some() && self.search.is_empty() {
                    ui.vertical_centered(|ui| {
                        if ui.add_enabled(!self.loading, egui::Button::new("Charger plus")).clicked() {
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
                ui.label(RichText::new(self.app_name(m.appid).to_string()).strong());
                ui.label(RichText::new(format!("P{p}")).small().color(accent)).on_hover_text("Priorité");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("🗑").on_hover_text("Supprimer du serveur").clicked() {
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
        });
        ui.add_space(4.0);
    }

    // ------------------------------------------------------------ réglages

    fn settings_tab(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.set_max_width(640.0);
                section(ui, "Serveur");
                egui::Grid::new("srv").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label("URL");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.url_edit).hint_text("https://gotify.exemple.fr").desired_width(320.0));
                        if ui.small_button("📋 Coller").on_hover_text("Coller depuis le presse-papiers").clicked() {
                            if let Some(t) = sys::clipboard_text() {
                                self.url_edit = t;
                            }
                        }
                    });
                    ui.end_row();
                    ui.label("Token client");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.token_edit).password(!self.show_token).desired_width(320.0));
                        if ui.small_button("📋 Coller").on_hover_text("Coller depuis le presse-papiers").clicked() {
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
                ui.weak("Dans l'interface web Gotify : Clients → Créer un client, puis copiez son token (pas un token d'application).");
                ui.horizontal(|ui| {
                    let changed = gotify::normalize_url(&self.url_edit) != self.cfg.server_url || self.token_edit.trim() != self.cfg.token;
                    if ui.add_enabled(!self.testing, egui::Button::new(if changed { "Enregistrer et connecter" } else { "Tester la connexion" })).clicked() {
                        self.cfg.server_url = gotify::normalize_url(&self.url_edit);
                        self.url_edit = self.cfg.server_url.clone();
                        self.cfg.token = self.token_edit.trim().to_string();
                        self.testing = true;
                        self.test = None;
                        self.job(|c| {
                            Done::Test(c.version().and_then(|v| c.current_user().map(|u| format!("Connecté en tant que « {} » — Gotify {}", u.name, v.version))))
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
                ui.checkbox(&mut self.cfg.accept_invalid_certs, "Accepter les certificats non valides (auto-signés)")
                    .on_hover_text("À éviter : préférez installer votre autorité de certification dans Windows.");

                section(ui, "Notifications");
                ui.checkbox(&mut self.cfg.notifications, "Afficher les notifications Windows");
                ui.add_enabled_ui(self.cfg.notifications, |ui| {
                    ui.checkbox(&mut self.cfg.sound, "Jouer un son");
                    egui::Grid::new("prio").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                        ui.label("Ignorer en dessous de la priorité");
                        ui.add(egui::Slider::new(&mut self.cfg.min_priority, 0..=10));
                        ui.end_row();
                        ui.label("Bannière à partir de la priorité")
                            .on_hover_text("En dessous : discret, directement dans le centre de notifications.");
                        ui.add(egui::Slider::new(&mut self.cfg.banner_min_priority, 0..=10));
                        ui.end_row();
                        ui.label("Reste affichée à partir de la priorité")
                            .on_hover_text("La notification reste à l'écran jusqu'à ce que vous la fermiez.");
                        ui.add(egui::Slider::new(&mut self.cfg.sticky_min_priority, 0..=11).custom_formatter(|v, _| if v > 10.0 { "jamais".into() } else { format!("{v}") }));
                        ui.end_row();
                    });
                    ui.checkbox(&mut self.cfg.catch_up, "Afficher les messages manqués à la reconnexion");
                    if !self.apps.is_empty() {
                        ui.collapsing("Notifications par application", |ui| {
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
                    if ui.button("🔔 Envoyer une notification de test").clicked() {
                        send_test_toast(self.cfg.sound);
                    }
                    if ui.button("Paramètres de notification Windows…").on_hover_text("Style des bannières, écran de verrouillage, Ne pas déranger…").clicked() {
                        sys::open_url("ms-settings:notifications");
                    }
                });
                ui.weak("Gotify Lite n'apparaît dans les paramètres Windows qu'après sa première notification.");

                section(ui, "Silence");
                ui.horizontal_wrapped(|ui| {
                    let now = sys::now_unix();
                    for (label, mins) in [("30 min", 30u64), ("1 h", 60), ("4 h", 240), ("8 h", 480)] {
                        if ui.button(label).clicked() {
                            self.cfg.mute_until = now + mins * 60;
                        }
                    }
                    if ui.button("Indéfiniment").clicked() {
                        self.cfg.mute_until = MUTE_FOREVER;
                    }
                    if ui.add_enabled(self.cfg.manual_mute_active(now), egui::Button::new("Réactiver")).clicked() {
                        self.cfg.mute_until = 0;
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.cfg.quiet_enabled, "Heures calmes chaque jour de");
                    ui.add_enabled_ui(self.cfg.quiet_enabled, |ui| {
                        time_edit(ui, &mut self.cfg.quiet_start);
                        ui.label("à");
                        time_edit(ui, &mut self.cfg.quiet_end);
                    });
                });
                ui.horizontal(|ui| {
                    ui.label("Pendant un silence, laisser passer à partir de la priorité");
                    ui.add(egui::Slider::new(&mut self.cfg.silence_bypass_priority, 0..=11).custom_formatter(|v, _| if v > 10.0 { "jamais".into() } else { format!("{v}") }));
                });
                ui.weak("En silence, les messages arrivent quand même dans le centre de notifications, sans son ni bannière.");

                section(ui, "Général");
                if ui.checkbox(&mut self.autostart, "Lancer au démarrage de Windows").changed() {
                    sys::set_autostart(self.autostart);
                    self.autostart = sys::autostart_enabled();
                }
                ui.horizontal(|ui| {
                    ui.label("Thème");
                    ui.selectable_value(&mut self.cfg.theme, "system".to_string(), "Système");
                    ui.selectable_value(&mut self.cfg.theme, "light".to_string(), "☀ Clair");
                    ui.selectable_value(&mut self.cfg.theme, "dark".to_string(), "🌙 Sombre");
                });
                ui.horizontal(|ui| {
                    if ui.button("Dossier des données").clicked() {
                        sys::open_url(&sys::local_dir().display().to_string());
                    }
                    if self.daemon_running && ui.button("Arrêter le service de fond").clicked() {
                        sys::stop_daemon();
                    }
                });
                ui.add_space(8.0);
                ui.weak(format!("Gotify Lite {} · réglages enregistrés automatiquement", env!("CARGO_PKG_VERSION")));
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

impl eframe::App for Gui {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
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
                            ui.label(format!("⚠ {} : aucune bannière ne peut s'afficher.", self.state.toasts_blocked));
                            if ui.button("Ouvrir les paramètres Windows").clicked() {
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
        title: "Notification de test",
        body: "Gotify Lite fonctionne : les messages de votre serveur s'afficheront ainsi.",
        app_name: sys::APP_NAME,
        icon: icon.exists().then_some(icon.as_path()),
        launch: "gotify-lite:open",
        tag: "test",
        group: "test",
        delivery: crate::config::Delivery { popup: true, sound, sticky: false },
    });
}
