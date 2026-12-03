//! Traductions. Le texte français sert de clé (style gettext) ; chaque ligne du tableau
//! contient obligatoirement les 5 langues, et un test vérifie que chaque texte de l'appli y figure.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Fr = 0,
    En = 1,
    Nl = 2,
    De = 3,
    Es = 4,
}

/// (code, nom affiché dans sa propre langue)
pub const LANGUAGES: [(&str, &str); 5] =
    [("en", "English"), ("fr", "Français"), ("nl", "Nederlands"), ("de", "Deutsch"), ("es", "Español")];

static CURRENT: AtomicU8 = AtomicU8::new(Lang::En as u8);

fn from_code(code: &str) -> Option<Lang> {
    Some(match code.get(..2)?.to_ascii_lowercase().as_str() {
        "fr" => Lang::Fr,
        "en" => Lang::En,
        "nl" => Lang::Nl,
        "de" => Lang::De,
        "es" => Lang::Es,
        _ => return None,
    })
}

/// Langue de l'interface Windows (anglais si non prise en charge).
pub fn system_lang() -> Lang {
    use windows::Win32::Globalization::GetUserDefaultUILanguage;
    let primary = unsafe { GetUserDefaultUILanguage() } & 0x3ff;
    match primary {
        0x0c => Lang::Fr,
        0x13 => Lang::Nl,
        0x07 => Lang::De,
        0x0a => Lang::Es,
        _ => Lang::En,
    }
}

/// `"auto"` (ou inconnu) = langue de Windows.
pub fn set(code: &str) {
    let l = from_code(code).unwrap_or_else(system_lang);
    CURRENT.store(l as u8, Ordering::Relaxed);
}

pub fn current() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        0 => Lang::Fr,
        2 => Lang::Nl,
        3 => Lang::De,
        4 => Lang::Es,
        _ => Lang::En,
    }
}

fn index() -> &'static HashMap<&'static str, &'static [&'static str; 5]> {
    static I: OnceLock<HashMap<&'static str, &'static [&'static str; 5]>> = OnceLock::new();
    I.get_or_init(|| TABLE.iter().map(|row| (row[0], row)).collect())
}

/// Traduit `key` (texte français) ; renvoie la clé si elle est absente du tableau.
pub fn t(key: &str) -> &str {
    match index().get(key) {
        Some(row) => row[current() as usize],
        None => key,
    }
}

/// Traduit puis remplace chaque `{}` par l'argument suivant.
pub fn tf(key: &str, args: &[&dyn Display]) -> String {
    let mut out = String::new();
    let mut args = args.iter();
    let mut parts = t(key).split("{}").peekable();
    while let Some(p) = parts.next() {
        out.push_str(p);
        if parts.peek().is_some()
            && let Some(a) = args.next()
        {
            out.push_str(&a.to_string());
        }
    }
    out
}

/// Texte traduit au moment de l'affichage (et non à sa création) : un message d'erreur
/// conservé suit ainsi un changement de langue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Raw(String),
    Key(&'static str, Vec<Text>),
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Text::Raw(s) => f.write_str(s),
            Text::Key(k, args) if args.is_empty() => f.write_str(t(k)),
            Text::Key(k, args) => {
                let args: Vec<&dyn Display> = args.iter().map(|a| a as &dyn Display).collect();
                f.write_str(&tf(k, &args))
            }
        }
    }
}

/// Argument de `tr!` : un `Text` reste traduisible, le reste est figé tel quel.
pub trait ToText {
    fn to_text(self) -> Text;
}

impl ToText for Text {
    fn to_text(self) -> Text {
        self
    }
}

macro_rules! raw_to_text {
    ($($t:ty),*) => {$(
        impl ToText for $t {
            fn to_text(self) -> Text {
                Text::Raw(self.to_string())
            }
        }
    )*};
}
raw_to_text!(String, &String, &str, u16, u32, u64, i64, usize);

/// Comme `t!`/`tf!`, mais la traduction est faite à l'affichage.
#[macro_export]
macro_rules! tr {
    ($k:literal) => {
        $crate::i18n::Text::Key($k, Vec::new())
    };
    ($k:literal, $($a:expr),+ $(,)?) => {
        $crate::i18n::Text::Key($k, vec![$($crate::i18n::ToText::to_text($a)),+])
    };
}

/// Marque une clé traduite plus tard avec `t(…)` (vérifiée par le test `every_key_translated`).
#[macro_export]
macro_rules! k {
    ($k:literal) => {
        $k
    };
}

#[macro_export]
macro_rules! t {
    ($k:literal) => {
        $crate::i18n::t($k)
    };
}

#[macro_export]
macro_rules! tf {
    ($k:literal, $($a:expr),+ $(,)?) => {
        $crate::i18n::tf($k, &[$(&$a as &dyn std::fmt::Display),+])
    };
}

//  Français | English | Nederlands | Deutsch | Español
static TABLE: &[[&str; 5]] = &[
    // ---- En-tête, onglets, état
    ["Messages", "Messages", "Berichten", "Nachrichten", "Mensajes"],
    ["Paramètres", "Settings", "Instellingen", "Einstellungen", "Ajustes"],
    ["Service arrêté", "Service stopped", "Service gestopt", "Dienst gestoppt", "Servicio detenido"],
    ["Connecté · {}", "Connected · {}", "Verbonden · {}", "Verbunden · {}", "Conectado · {}"],
    ["Connexion…", "Connecting…", "Verbinden…", "Verbinde…", "Conectando…"],
    ["Non configuré", "Not configured", "Niet geconfigureerd", "Nicht eingerichtet", "Sin configurar"],
    ["Déconnecté", "Disconnected", "Niet verbonden", "Getrennt", "Desconectado"],
    ["Démarrer", "Start", "Starten", "Starten", "Iniciar"],
    ["⚠ {} : aucune bannière ne peut s'afficher.", "⚠ {}: no banner can be shown.", "⚠ {}: er kunnen geen meldingen verschijnen.", "⚠ {}: Es können keine Banner angezeigt werden.", "⚠ {}: no se pueden mostrar avisos."],
    ["Ouvrir les paramètres Windows", "Open Windows settings", "Windows-instellingen openen", "Windows-Einstellungen öffnen", "Abrir la configuración de Windows"],
    // ---- Messages
    ["Aucun serveur configuré.", "No server configured.", "Geen server ingesteld.", "Kein Server eingerichtet.", "Ningún servidor configurado."],
    ["Configurer le serveur", "Set up server", "Server instellen", "Server einrichten", "Configurar servidor"],
    ["Toutes  ({})", "All  ({})", "Alle  ({})", "Alle  ({})", "Todas  ({})"],
    ["Réactiver les notifications", "Unmute notifications", "Meldingen weer inschakelen", "Benachrichtigungen wieder aktivieren", "Reactivar notificaciones"],
    ["Couper les notifications", "Mute notifications", "Meldingen dempen", "Benachrichtigungen stummschalten", "Silenciar notificaciones"],
    ["🔍 Rechercher…", "🔍 Search…", "🔍 Zoeken…", "🔍 Suchen…", "🔍 Buscar…"],
    ["⟳ Actualiser", "⟳ Refresh", "⟳ Vernieuwen", "⟳ Aktualisieren", "⟳ Actualizar"],
    ["les messages de {}", "the messages from {}", "de berichten van {}", "die Nachrichten von {}", "los mensajes de {}"],
    ["tous les messages", "all messages", "alle berichten", "alle Nachrichten", "todos los mensajes"],
    ["Annuler", "Cancel", "Annuleren", "Abbrechen", "Cancelar"],
    ["Supprimer", "Delete", "Verwijderen", "Löschen", "Eliminar"],
    ["Supprimer {} du serveur ?", "Delete {} from the server?", "{} van de server verwijderen?", "{} vom Server löschen?", "¿Eliminar {} del servidor?"],
    ["🗑 Tout supprimer", "🗑 Delete all", "🗑 Alles verwijderen", "🗑 Alle löschen", "🗑 Eliminar todo"],
    ["Supprime {} du serveur", "Deletes {} from the server", "Verwijdert {} van de server", "Löscht {} vom Server", "Elimina {} del servidor"],
    ["Aucun message", "No messages", "Geen berichten", "Keine Nachrichten", "Sin mensajes"],
    ["Charger plus", "Load more", "Meer laden", "Mehr laden", "Cargar más"],
    ["Priorité", "Priority", "Prioriteit", "Priorität", "Prioridad"],
    ["Supprimer du serveur", "Delete from server", "Van server verwijderen", "Vom Server löschen", "Eliminar del servidor"],
    ["Ouvrir l'image", "Open image", "Afbeelding openen", "Bild öffnen", "Abrir imagen"],
    ["🖼 Image jointe (non chargée)", "🖼 Attached image (not loaded)", "🖼 Bijgevoegde afbeelding (niet geladen)", "🖼 Angehängtes Bild (nicht geladen)", "🖼 Imagen adjunta (no cargada)"],
    ["Impossible d'enregistrer : {}", "Could not save: {}", "Opslaan mislukt: {}", "Speichern fehlgeschlagen: {}", "No se pudo guardar: {}"],
    // ---- Réglages : serveur
    ["Serveur", "Server", "Server", "Server", "Servidor"],
    ["URL", "URL", "URL", "URL", "URL"],
    ["https://gotify.exemple.fr", "https://gotify.example.com", "https://gotify.voorbeeld.nl", "https://gotify.beispiel.de", "https://gotify.ejemplo.es"],
    ["📋 Coller", "📋 Paste", "📋 Plakken", "📋 Einfügen", "📋 Pegar"],
    ["Coller depuis le presse-papiers", "Paste from clipboard", "Plakken vanaf klembord", "Aus der Zwischenablage einfügen", "Pegar desde el portapapeles"],
    ["Token client", "Client token", "Client-token", "Client-Token", "Token de cliente"],
    [
        "Dans l'interface web Gotify : Clients → Créer un client, puis copiez son token (pas un token d'application).",
        "In the Gotify web UI: Clients → Create client, then copy its token (not an application token).",
        "In de Gotify-webinterface: Clients → Client aanmaken, kopieer dan het token (geen applicatietoken).",
        "In der Gotify-Weboberfläche: Clients → Client erstellen, dann dessen Token kopieren (kein Anwendungs-Token).",
        "En la interfaz web de Gotify: Clients → Crear cliente y copia su token (no un token de aplicación).",
    ],
    ["Enregistrer et connecter", "Save and connect", "Opslaan en verbinden", "Speichern und verbinden", "Guardar y conectar"],
    ["Tester la connexion", "Test connection", "Verbinding testen", "Verbindung testen", "Probar conexión"],
    ["Connecté en tant que « {} » — Gotify {}", "Connected as “{}” — Gotify {}", "Verbonden als ‘{}’ — Gotify {}", "Verbunden als „{}“ — Gotify {}", "Conectado como «{}» — Gotify {}"],
    ["Accepter les certificats non valides (auto-signés)", "Accept invalid (self-signed) certificates", "Ongeldige (zelfondertekende) certificaten accepteren", "Ungültige (selbstsignierte) Zertifikate akzeptieren", "Aceptar certificados no válidos (autofirmados)"],
    [
        "À éviter : préférez installer votre autorité de certification dans Windows.",
        "Not recommended: install your certificate authority in Windows instead.",
        "Af te raden: installeer liever uw certificaatautoriteit in Windows.",
        "Nicht empfohlen: Installieren Sie besser Ihre Zertifizierungsstelle in Windows.",
        "No recomendado: mejor instala tu autoridad de certificación en Windows.",
    ],
    // ---- Réglages : notifications
    ["Notifications", "Notifications", "Meldingen", "Benachrichtigungen", "Notificaciones"],
    ["Afficher les notifications Windows", "Show Windows notifications", "Windows-meldingen tonen", "Windows-Benachrichtigungen anzeigen", "Mostrar notificaciones de Windows"],
    ["Jouer un son", "Play a sound", "Geluid afspelen", "Ton abspielen", "Reproducir sonido"],
    ["Ignorer en dessous de la priorité", "Ignore below priority", "Negeren onder prioriteit", "Ignorieren unter Priorität", "Ignorar por debajo de la prioridad"],
    ["Bannière à partir de la priorité", "Banner from priority", "Melding vanaf prioriteit", "Banner ab Priorität", "Aviso a partir de la prioridad"],
    [
        "En dessous : discret, directement dans le centre de notifications.",
        "Below that: silent, straight to the notification center.",
        "Daaronder: stil, direct naar het meldingencentrum.",
        "Darunter: lautlos, direkt in die Mitteilungszentrale.",
        "Por debajo: discreto, directamente al centro de notificaciones.",
    ],
    ["Reste affichée à partir de la priorité", "Stays on screen from priority", "Blijft zichtbaar vanaf prioriteit", "Bleibt sichtbar ab Priorität", "Permanece visible a partir de la prioridad"],
    [
        "La notification reste à l'écran jusqu'à ce que vous la fermiez.",
        "The notification stays on screen until you dismiss it.",
        "De melding blijft zichtbaar tot u ze sluit.",
        "Die Benachrichtigung bleibt sichtbar, bis Sie sie schließen.",
        "La notificación permanece en pantalla hasta que la cierres.",
    ],
    ["jamais", "never", "nooit", "nie", "nunca"],
    ["Afficher les messages manqués à la reconnexion", "Show missed messages after reconnecting", "Gemiste berichten tonen na opnieuw verbinden", "Verpasste Nachrichten nach erneuter Verbindung anzeigen", "Mostrar mensajes perdidos al reconectar"],
    ["Notifications par application", "Notifications per application", "Meldingen per applicatie", "Benachrichtigungen pro Anwendung", "Notificaciones por aplicación"],
    ["🔔 Envoyer une notification de test", "🔔 Send a test notification", "🔔 Testmelding versturen", "🔔 Testbenachrichtigung senden", "🔔 Enviar notificación de prueba"],
    ["Paramètres de notification Windows…", "Windows notification settings…", "Windows-meldingsinstellingen…", "Windows-Benachrichtigungseinstellungen…", "Configuración de notificaciones de Windows…"],
    [
        "Style des bannières, écran de verrouillage, Ne pas déranger…",
        "Banner style, lock screen, Do not disturb…",
        "Stijl van meldingen, vergrendelscherm, Niet storen…",
        "Bannerstil, Sperrbildschirm, Nicht stören…",
        "Estilo de avisos, pantalla de bloqueo, No molestar…",
    ],
    [
        "Gotify Lite n'apparaît dans les paramètres Windows qu'après sa première notification.",
        "Gotify Lite only shows up in Windows settings after its first notification.",
        "Gotify Lite verschijnt pas in de Windows-instellingen na de eerste melding.",
        "Gotify Lite erscheint erst nach der ersten Benachrichtigung in den Windows-Einstellungen.",
        "Gotify Lite solo aparece en la configuración de Windows tras su primera notificación.",
    ],
    // ---- Réglages : silence
    ["Silence", "Do not disturb", "Niet storen", "Nicht stören", "No molestar"],
    ["Indéfiniment", "Indefinitely", "Onbeperkt", "Unbegrenzt", "Indefinidamente"],
    ["Réactiver", "Resume", "Hervatten", "Fortsetzen", "Reanudar"],
    ["Heures calmes chaque jour de", "Quiet hours every day from", "Stille uren elke dag van", "Ruhezeit täglich von", "Horas de silencio cada día de"],
    ["à", "to", "tot", "bis", "a"],
    ["Pendant un silence, laisser passer à partir de la priorité", "While muted, still show from priority", "Tijdens stilte toch tonen vanaf prioriteit", "Bei Ruhe trotzdem anzeigen ab Priorität", "En silencio, mostrar igualmente a partir de la prioridad"],
    [
        "En silence, les messages arrivent quand même dans le centre de notifications, sans son ni bannière.",
        "While muted, messages still reach the notification center, without sound or banner.",
        "Tijdens stilte komen berichten nog steeds in het meldingencentrum, zonder geluid of melding.",
        "Bei Ruhe landen Nachrichten weiterhin in der Mitteilungszentrale, ohne Ton und Banner.",
        "En silencio, los mensajes siguen llegando al centro de notificaciones, sin sonido ni aviso.",
    ],
    // ---- Réglages : général
    ["Général", "General", "Algemeen", "Allgemein", "General"],
    ["Lancer au démarrage de Windows", "Start with Windows", "Starten met Windows", "Mit Windows starten", "Iniciar con Windows"],
    ["Afficher les images (icônes des applications, images jointes)", "Show images (application icons, attached images)", "Afbeeldingen tonen (applicatiepictogrammen, bijlagen)", "Bilder anzeigen (Anwendungssymbole, angehängte Bilder)", "Mostrar imágenes (iconos de aplicaciones, imágenes adjuntas)"],
    ["Thème", "Theme", "Thema", "Design", "Tema"],
    ["Système", "System", "Systeem", "System", "Sistema"],
    ["☀ Clair", "☀ Light", "☀ Licht", "☀ Hell", "☀ Claro"],
    ["🌙 Sombre", "🌙 Dark", "🌙 Donker", "🌙 Dunkel", "🌙 Oscuro"],
    ["Langue", "Language", "Taal", "Sprache", "Idioma"],
    ["Automatique (Windows)", "Automatic (Windows)", "Automatisch (Windows)", "Automatisch (Windows)", "Automático (Windows)"],
    ["Arrêter le service de fond", "Stop background service", "Achtergronddienst stoppen", "Hintergrunddienst beenden", "Detener servicio en segundo plano"],
    ["Gotify Lite {} · réglages enregistrés automatiquement", "Gotify Lite {} · settings are saved automatically", "Gotify Lite {} · instellingen worden automatisch opgeslagen", "Gotify Lite {} · Einstellungen werden automatisch gespeichert", "Gotify Lite {} · los ajustes se guardan automáticamente"],
    // ---- Réglages : dossier des données
    ["Dossier des données", "Data folder", "Gegevensmap", "Datenordner", "Carpeta de datos"],
    ["Emplacement :", "Location:", "Locatie:", "Speicherort:", "Ubicación:"],
    ["(par défaut)", "(default)", "(standaard)", "(Standard)", "(predeterminada)"],
    ["📂 Ouvrir", "📂 Open", "📂 Openen", "📂 Öffnen", "📂 Abrir"],
    ["Changer…", "Change…", "Wijzigen…", "Ändern…", "Cambiar…"],
    ["Revenir à l'emplacement par défaut", "Back to default location", "Terug naar standaardlocatie", "Zurück zum Standardort", "Volver a la ubicación predeterminada"],
    ["Données déplacées vers {}", "Data moved to {}", "Gegevens verplaatst naar {}", "Daten verschoben nach {}", "Datos movidos a {}"],
    [
        "Déplacer les réglages, l'historique local et les icônes vers :\n{}",
        "Move settings, local history and icons to:\n{}",
        "Instellingen, lokale geschiedenis en pictogrammen verplaatsen naar:\n{}",
        "Einstellungen, lokalen Verlauf und Symbole verschieben nach:\n{}",
        "Mover ajustes, historial local e iconos a:\n{}",
    ],
    ["Déplacer les données", "Move data", "Gegevens verplaatsen", "Daten verschieben", "Mover datos"],
    [
        "Le token reste chiffré pour votre session Windows : il n'est utilisable que par votre compte.",
        "The token stays encrypted for your Windows session: only your account can use it.",
        "Het token blijft versleuteld voor uw Windows-sessie: alleen uw account kan het gebruiken.",
        "Das Token bleibt für Ihre Windows-Sitzung verschlüsselt: Nur Ihr Konto kann es verwenden.",
        "El token permanece cifrado para tu sesión de Windows: solo tu cuenta puede usarlo.",
    ],
    ["Choisir le dossier des données de Gotify Lite", "Choose the Gotify Lite data folder", "Kies de gegevensmap van Gotify Lite", "Datenordner für Gotify Lite wählen", "Elige la carpeta de datos de Gotify Lite"],
    ["C'est déjà le dossier utilisé.", "This folder is already in use.", "Deze map is al in gebruik.", "Dieser Ordner wird bereits verwendet.", "Esta carpeta ya está en uso."],
    ["Impossible de créer {} : {}", "Could not create {}: {}", "Kan {} niet aanmaken: {}", "{} konnte nicht erstellt werden: {}", "No se pudo crear {}: {}"],
    ["Dossier non accessible en écriture : {}", "Folder is not writable: {}", "Map is niet beschrijfbaar: {}", "Ordner ist nicht beschreibbar: {}", "La carpeta no admite escritura: {}"],
    ["Copie de {} : {}", "Copying {}: {}", "Kopiëren van {}: {}", "Kopieren von {}: {}", "Copiando {}: {}"],
    ["Copie des icônes : {}", "Copying icons: {}", "Pictogrammen kopiëren: {}", "Symbole kopieren: {}", "Copiando iconos: {}"],
    ["Impossible d'enregistrer le nouveau dossier dans le registre.", "Could not save the new folder in the registry.", "Kan de nieuwe map niet in het register opslaan.", "Der neue Ordner konnte nicht in der Registry gespeichert werden.", "No se pudo guardar la nueva carpeta en el registro."],
    // ---- Notifications
    ["Notification de test", "Test notification", "Testmelding", "Testbenachrichtigung", "Notificación de prueba"],
    ["Gotify Lite fonctionne : les messages de votre serveur s'afficheront ainsi.", "Gotify Lite works: messages from your server will look like this.", "Gotify Lite werkt: berichten van uw server zien er zo uit.", "Gotify Lite funktioniert: Nachrichten Ihres Servers sehen so aus.", "Gotify Lite funciona: los mensajes de tu servidor se verán así."],
    ["{} messages reçus pendant votre absence", "{} messages received while you were away", "{} berichten ontvangen tijdens uw afwezigheid", "{} Nachrichten während Ihrer Abwesenheit erhalten", "{} mensajes recibidos durante tu ausencia"],
    ["Ouvrir", "Open", "Openen", "Öffnen", "Abrir"],
    ["Fermer", "Dismiss", "Sluiten", "Schließen", "Cerrar"],
    ["Les notifications Windows sont désactivées pour votre session", "Windows notifications are turned off for your session", "Windows-meldingen zijn uitgeschakeld voor uw sessie", "Windows-Benachrichtigungen sind für Ihre Sitzung deaktiviert", "Las notificaciones de Windows están desactivadas para tu sesión"],
    ["Les notifications de Gotify Lite sont désactivées dans Windows", "Gotify Lite notifications are turned off in Windows", "Meldingen van Gotify Lite zijn uitgeschakeld in Windows", "Benachrichtigungen von Gotify Lite sind in Windows deaktiviert", "Las notificaciones de Gotify Lite están desactivadas en Windows"],
    ["Les notifications sont désactivées par une stratégie de groupe", "Notifications are disabled by group policy", "Meldingen zijn uitgeschakeld via groepsbeleid", "Benachrichtigungen sind per Gruppenrichtlinie deaktiviert", "Las notificaciones están desactivadas por una directiva de grupo"],
    ["Notifications refusées par Windows", "Notifications refused by Windows", "Meldingen geweigerd door Windows", "Benachrichtigungen von Windows abgelehnt", "Notificaciones rechazadas por Windows"],
    ["Notifications bloquées par Windows", "Notifications blocked by Windows", "Meldingen geblokkeerd door Windows", "Benachrichtigungen von Windows blockiert", "Notificaciones bloqueadas por Windows"],
    // ---- Icône (zone de notification)
    ["Ouvrir Gotify Lite", "Open Gotify Lite", "Gotify Lite openen", "Gotify Lite öffnen", "Abrir Gotify Lite"],
    ["Notifications activées", "Notifications enabled", "Meldingen ingeschakeld", "Benachrichtigungen aktiviert", "Notificaciones activadas"],
    ["30 minutes", "30 minutes", "30 minuten", "30 Minuten", "30 minutos"],
    ["1 heure", "1 hour", "1 uur", "1 Stunde", "1 hora"],
    ["4 heures", "4 hours", "4 uur", "4 Stunden", "4 horas"],
    ["Jusqu'à demain 8 h", "Until 8 AM tomorrow", "Tot morgen 8 uur", "Bis morgen 8 Uhr", "Hasta mañana a las 8"],
    ["Jusqu'à réactivation", "Until turned back on", "Tot ik het weer aanzet", "Bis zur Reaktivierung", "Hasta reactivarlo"],
    ["Réactiver le son et les bannières", "Turn sound and banners back on", "Geluid en meldingen weer aanzetten", "Ton und Banner wieder aktivieren", "Reactivar sonido y avisos"],
    ["Paramètres…", "Settings…", "Instellingen…", "Einstellungen…", "Ajustes…"],
    ["Reconnecter", "Reconnect", "Opnieuw verbinden", "Neu verbinden", "Reconectar"],
    ["Quitter", "Quit", "Afsluiten", "Beenden", "Salir"],
    ["Silence activé", "Do not disturb on", "Niet storen aan", "Nicht stören aktiv", "No molestar activado"],
    ["Silence encore {} h {}", "Muted for {} h {} more", "Nog {} u {} stil", "Noch {} Std. {} Ruhe", "Silencio durante {} h {} más"],
    ["Silence encore {} min", "Muted for {} more min", "Nog {} min stil", "Noch {} Min. Ruhe", "Silencio durante {} min más"],
    ["Heures calmes", "Quiet hours", "Stille uren", "Ruhezeit", "Horas de silencio"],
    ["Non configuré — cliquez pour régler", "Not configured — click to set up", "Niet geconfigureerd — klik om in te stellen", "Nicht eingerichtet — zum Einrichten klicken", "Sin configurar — haz clic para configurar"],
    ["Connecté à {}", "Connected to {}", "Verbonden met {}", "Verbunden mit {}", "Conectado a {}"],
    ["Déconnecté : {}", "Disconnected: {}", "Niet verbonden: {}", "Getrennt: {}", "Desconectado: {}"],
    ["Notifications désactivées", "Notifications off", "Meldingen uit", "Benachrichtigungen aus", "Notificaciones desactivadas"],
    ["connexion fermée par le serveur", "connection closed by server", "verbinding gesloten door server", "Verbindung vom Server getrennt", "conexión cerrada por el servidor"],
    ["plus de nouvelles du serveur (timeout)", "no response from server (timeout)", "geen reactie van server (time-out)", "keine Antwort vom Server (Zeitüberschreitung)", "sin respuesta del servidor (tiempo agotado)"],
    // ---- Erreurs réseau
    ["Réponse invalide : {}", "Invalid response: {}", "Ongeldig antwoord: {}", "Ungültige Antwort: {}", "Respuesta no válida: {}"],
    ["Token refusé (401/403) : vérifiez qu'il s'agit d'un token *client*", "Token rejected (401/403): make sure it is a *client* token", "Token geweigerd (401/403): controleer of het een *client*-token is", "Token abgelehnt (401/403): Prüfen Sie, ob es ein *Client*-Token ist", "Token rechazado (401/403): comprueba que sea un token de *cliente*"],
    ["Introuvable (404) : vérifiez l'URL du serveur", "Not found (404): check the server URL", "Niet gevonden (404): controleer de server-URL", "Nicht gefunden (404): Server-URL prüfen", "No encontrado (404): comprueba la URL del servidor"],
    ["Erreur HTTP {}", "HTTP error {}", "HTTP-fout {}", "HTTP-Fehler {}", "Error HTTP {}"],
    ["Certificat TLS refusé : {}", "TLS certificate rejected: {}", "TLS-certificaat geweigerd: {}", "TLS-Zertifikat abgelehnt: {}", "Certificado TLS rechazado: {}"],
    ["L'URL doit commencer par http:// ou https://", "The URL must start with http:// or https://", "De URL moet beginnen met http:// of https://", "Die URL muss mit http:// oder https:// beginnen", "La URL debe empezar por http:// o https://"],
    ["Token invalide", "Invalid token", "Ongeldig token", "Ungültiges Token", "Token no válido"],
    ["URL sans hôte", "URL has no host", "URL zonder host", "URL ohne Host", "URL sin host"],
    ["aucune adresse", "no address", "geen adres", "keine Adresse", "ninguna dirección"],
    ["Connexion impossible à {}:{} : {}", "Cannot connect to {}:{}: {}", "Kan geen verbinding maken met {}:{}: {}", "Keine Verbindung zu {}:{}: {}", "No se puede conectar a {}:{}: {}"],
    ["Token refusé (401) : utilisez un token *client*", "Token rejected (401): use a *client* token", "Token geweigerd (401): gebruik een *client*-token", "Token abgelehnt (401): Verwenden Sie ein *Client*-Token", "Token rechazado (401): usa un token de *cliente*"],
    // ---- Dates relatives
    ["à l'instant", "just now", "zojuist", "gerade eben", "ahora mismo"],
    ["il y a {} min", "{} min ago", "{} min geleden", "vor {} Min.", "hace {} min"],
    ["il y a {} h", "{} h ago", "{} u geleden", "vor {} Std.", "hace {} h"],
    ["hier", "yesterday", "gisteren", "gestern", "ayer"],
    ["DNS : {}", "DNS: {}", "DNS: {}", "DNS: {}", "DNS: {}"],
    ["il y a {} j", "{} d ago", "{} d geleden", "vor {} T.", "hace {} d"],
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Chaque `t!("…")` / `tf!("…", …)` du code doit exister dans le tableau.
    #[test]
    fn every_key_translated() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        let mut missing = Vec::new();
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            if path.ends_with("i18n.rs") {
                continue;
            }
            let src = std::fs::read_to_string(path).unwrap();
            for mac in ["t!(\"", "tf!(\"", "tr!(\"", "k!(\""] {
                for (i, _) in src.match_indices(mac) {
                    // Ignore `format!(`, `print!(`… : le macro doit commencer un identifiant.
                    if src[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let rest = &src[i + mac.len()..];
                    let mut key = String::new();
                    let mut chars = rest.chars();
                    while let Some(c) = chars.next() {
                        match c {
                            '\\' => match chars.next() {
                                Some('n') => key.push('\n'),
                                Some(o) => key.push(o),
                                None => {}
                            },
                            '"' => break,
                            c => key.push(c),
                        }
                    }
                    if !index().contains_key(key.as_str()) {
                        missing.push(key);
                    }
                }
            }
        }
        assert!(missing.is_empty(), "textes non traduits : {missing:#?}");
    }

    #[test]
    fn placeholders_match() {
        for row in TABLE {
            let n = row[0].matches("{}").count();
            for s in row {
                assert_eq!(s.matches("{}").count(), n, "{row:?}");
            }
        }
    }

    #[test]
    fn no_duplicate_keys() {
        assert_eq!(index().len(), TABLE.len());
    }

    /// Les tests qui changent la langue globale ne doivent pas s'exécuter en même temps.
    static LANG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn format() {
        let _g = LANG_LOCK.lock().unwrap();
        CURRENT.store(Lang::En as u8, Ordering::Relaxed);
        assert_eq!(tf("Connexion impossible à {}:{} : {}", &[&"h", &443, &"x"]), "Cannot connect to h:443: x");
        assert_eq!(t("texte inconnu"), "texte inconnu");
    }

    #[test]
    fn text_follows_language() {
        let _g = LANG_LOCK.lock().unwrap();
        let e = tr!("Connexion impossible à {}:{} : {}", "h", 443u16, tr!("aucune adresse"));
        CURRENT.store(Lang::En as u8, Ordering::Relaxed);
        assert_eq!(e.to_string(), "Cannot connect to h:443: no address");
        CURRENT.store(Lang::De as u8, Ordering::Relaxed);
        assert_eq!(e.to_string(), "Keine Verbindung zu h:443: keine Adresse");
        CURRENT.store(Lang::En as u8, Ordering::Relaxed);
    }
}
