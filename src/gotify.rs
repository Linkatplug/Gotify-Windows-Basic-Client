//! Client Gotify : API REST (ureq) et flux WebSocket (tungstenite), TLS natif Windows (SChannel).

use serde::Deserialize;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use tungstenite::client::IntoClientRequest;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Connector, WebSocket};

use crate::config::Config;
use crate::i18n::Text;

#[derive(Clone, Debug, Deserialize)]
pub struct Message {
    pub id: u64,
    pub appid: u64,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub priority: Option<i64>,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub extras: Option<serde_json::Value>,
}

impl Message {
    pub fn priority(&self) -> i64 {
        self.priority.unwrap_or(0)
    }
    /// URL à ouvrir au clic (`client::notification.click.url`), uniquement http(s).
    pub fn click_url(&self) -> Option<String> {
        let url = self.extras.as_ref()?.pointer("/client::notification/click/url")?.as_str()?;
        let l = url.to_ascii_lowercase();
        (l.starts_with("https://") || l.starts_with("http://")).then(|| url.to_string())
    }
    /// Grande image jointe (`client::notification.bigImageUrl`), uniquement http(s).
    pub fn big_image_url(&self) -> Option<String> {
        let url = self.extras.as_ref()?.pointer("/client::notification/bigImageUrl")?.as_str()?;
        let l = url.to_ascii_lowercase();
        (l.starts_with("https://") || l.starts_with("http://")).then(|| url.to_string())
    }
    pub fn is_markdown(&self) -> bool {
        self.extras
            .as_ref()
            .and_then(|e| e.pointer("/client::display/contentType"))
            .and_then(|v| v.as_str())
            == Some("text/markdown")
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct App {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub image: String,
}

#[derive(Debug, Deserialize)]
pub struct Paging {
    #[serde(default)]
    pub since: u64,
    #[serde(default)]
    pub next: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PagedMessages {
    pub messages: Vec<Message>,
    pub paging: Paging,
}

#[derive(Debug, Deserialize)]
pub struct User {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct Version {
    pub version: String,
}

pub type Result<T> = std::result::Result<T, String>;

pub fn normalize_url(url: &str) -> String {
    let u = url.trim().trim_end_matches('/');
    if u.is_empty() || u.contains("://") { u.to_string() } else { format!("https://{u}") }
}

pub struct Client {
    base: String,
    token: String,
    agent: ureq::Agent,
}

impl Client {
    pub fn new(cfg: &Config) -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .disable_verification(cfg.accept_invalid_certs)
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(Duration::from_secs(15)))
            .user_agent(concat!("gotify-lite/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Self { base: normalize_url(&cfg.server_url), token: cfg.token.trim().to_string(), agent }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.agent
            .get(format!("{}{}", self.base, path))
            .header("X-Gotify-Key", &self.token)
            .call()
            .map_err(describe)?
            .body_mut()
            .read_json::<T>()
            .map_err(|e| tf!("Réponse invalide : {}", e))
    }

    fn delete(&self, path: &str) -> Result<()> {
        self.agent
            .delete(format!("{}{}", self.base, path))
            .header("X-Gotify-Key", &self.token)
            .call()
            .map(|_| ())
            .map_err(describe)
    }

    pub fn version(&self) -> Result<Version> {
        self.get("/version")
    }
    pub fn current_user(&self) -> Result<User> {
        self.get("/current/user")
    }
    pub fn applications(&self) -> Result<Vec<App>> {
        self.get("/application")
    }
    /// Messages du plus récent au plus ancien ; `since` = pagination (ids < since).
    pub fn messages(&self, limit: u32, since: Option<u64>) -> Result<PagedMessages> {
        match since {
            Some(s) => self.get(&format!("/message?limit={limit}&since={s}")),
            None => self.get(&format!("/message?limit={limit}")),
        }
    }
    pub fn delete_message(&self, id: u64) -> Result<()> {
        self.delete(&format!("/message/{id}"))
    }
    pub fn delete_app_messages(&self, app: u64) -> Result<()> {
        self.delete(&format!("/application/{app}/message"))
    }
    pub fn delete_all(&self) -> Result<()> {
        self.delete("/message")
    }

    /// Chemin local de l'image d'une appli, téléchargée et mise en cache si besoin.
    pub fn app_icon(&self, app: &App) -> Option<std::path::PathBuf> {
        if app.image.is_empty() {
            return None;
        }
        let dir = crate::sys::local_dir().join("icons");
        let _ = std::fs::create_dir_all(&dir);
        // Nom dérivé du chemin serveur : change quand l'image change.
        let h = app.image.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
        let p = dir.join(format!("{}-{h:016x}.png", app.id));
        if !p.exists() {
            let bytes = self.download(&app.image).ok()?;
            std::fs::write(&p, bytes).ok()?;
        }
        Some(p)
    }

    /// Télécharge une URL externe (image jointe) sans envoyer le token.
    pub fn fetch_external(&self, url: &str) -> Result<Vec<u8>> {
        self.agent
            .get(url)
            .call()
            .map_err(describe)?
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| e.to_string())
    }

    pub fn download(&self, path: &str) -> Result<Vec<u8>> {
        self.agent
            .get(format!("{}/{}", self.base, path.trim_start_matches('/')))
            .header("X-Gotify-Key", &self.token)
            .call()
            .map_err(describe)?
            .body_mut()
            .with_config()
            .limit(2 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| e.to_string())
    }
}

fn describe(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(401) | ureq::Error::StatusCode(403) => t!("Token refusé (401/403) : vérifiez qu'il s'agit d'un token *client*").into(),
        ureq::Error::StatusCode(404) => t!("Introuvable (404) : vérifiez l'URL du serveur").into(),
        ureq::Error::StatusCode(c) => tf!("Erreur HTTP {}", c),
        other => {
            let s = other.to_string();
            if s.to_lowercase().contains("certificate") || s.contains("0x800B") {
                tf!("Certificat TLS refusé : {}", s)
            } else {
                s
            }
        }
    }
}

pub type Stream = WebSocket<MaybeTlsStream<TcpStream>>;

/// Ouvre le flux temps réel. Retourne aussi un clone du socket TCP pour pouvoir
/// interrompre la lecture bloquante depuis un autre thread (shutdown).
pub fn connect_stream(cfg: &Config, read_timeout: Duration) -> std::result::Result<(Stream, TcpStream), Text> {
    let raw = |e: &dyn std::fmt::Display| Text::Raw(e.to_string());
    let base = normalize_url(&cfg.server_url);
    let ws_url = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}/stream")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}/stream")
    } else {
        return Err(tr!("L'URL doit commencer par http:// ou https://"));
    };
    let mut req = ws_url.as_str().into_client_request().map_err(|e| raw(&e))?;
    let token = tungstenite::http::HeaderValue::from_str(cfg.token.trim()).map_err(|_| tr!("Token invalide"))?;
    req.headers_mut().insert("X-Gotify-Key", token);

    let uri = req.uri().clone();
    let host = uri.host().ok_or_else(|| tr!("URL sans hôte"))?.trim_start_matches('[').trim_end_matches(']').to_string();
    let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("wss") { 443 } else { 80 });
    let addrs: Vec<_> = (host.as_str(), port).to_socket_addrs().map_err(|e| tr!("DNS : {}", e.to_string()))?.collect();
    let mut last_err = tr!("aucune adresse");
    let tcp = addrs
        .iter()
        .find_map(|a| match TcpStream::connect_timeout(a, Duration::from_secs(10)) {
            Ok(s) => Some(s),
            Err(e) => {
                last_err = raw(&e);
                None
            }
        })
        .ok_or_else(|| tr!("Connexion impossible à {}:{} : {}", &host, port, last_err))?;
    tcp.set_nodelay(true).ok();
    tcp.set_read_timeout(Some(Duration::from_secs(15))).ok(); // handshake
    let handle = tcp.try_clone().map_err(|e| raw(&e))?;

    let connector = if uri.scheme_str() == Some("wss") {
        let tls = native_tls::TlsConnector::builder()
            .danger_accept_invalid_certs(cfg.accept_invalid_certs)
            .danger_accept_invalid_hostnames(cfg.accept_invalid_certs)
            .build()
            .map_err(|e| raw(&e))?;
        Connector::NativeTls(tls)
    } else {
        Connector::Plain
    };
    let (mut ws, _resp) = tungstenite::client_tls_with_config(req, tcp, None, Some(connector)).map_err(|e| match e {
        tungstenite::HandshakeError::Failure(tungstenite::Error::Http(r)) if r.status() == 401 => {
            tr!("Token refusé (401) : utilisez un token *client*")
        }
        other => raw(&other),
    })?;
    // Sous Windows, SO_RCVTIMEO n'est pas partagé entre handles dupliqués : on règle le socket réellement lu.
    match ws.get_mut() {
        MaybeTlsStream::Plain(s) => s.set_read_timeout(Some(read_timeout)).ok(),
        MaybeTlsStream::NativeTls(s) => s.get_ref().set_read_timeout(Some(read_timeout)).ok(),
        _ => None,
    };
    Ok((ws, handle))
}

/// Retire le balisage Markdown le plus courant pour un affichage texte brut.
pub fn strip_markdown(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for line in s.lines() {
        let l = line.trim_start_matches(['#', '>']).trim_start();
        let l = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")).map(|r| format!("• {r}")).unwrap_or_else(|| l.to_string());
        // [texte](url) -> texte ; ![alt](url) -> alt
        let mut res = String::new();
        let mut rest = l.as_str();
        while let Some(start) = rest.find('[') {
            let Some(mid) = rest[start..].find("](") else { break };
            let Some(end) = rest[start + mid..].find(')') else { break };
            let before = rest[..start].trim_end_matches('!');
            res.push_str(before);
            res.push_str(&rest[start + 1..start + mid]);
            rest = &rest[start + mid + end + 1..];
        }
        res.push_str(rest);
        out.push_str(&res.replace("**", "").replace("__", "").replace('`', ""));
        out.push('\n');
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown() {
        assert_eq!(strip_markdown("# Titre\n- **gras** et [lien](http://x)\n![img](a.png)"), "Titre\n• gras et lien\nimg");
    }

    #[test]
    fn url() {
        assert_eq!(normalize_url(" gotify.example.com/ "), "https://gotify.example.com");
        assert_eq!(normalize_url("http://10.0.0.2:8080/gotify/"), "http://10.0.0.2:8080/gotify");
    }

    #[test]
    fn click_url_only_http() {
        let mk = |u: &str| Message {
            id: 1, appid: 1, message: String::new(), title: None, priority: None, date: String::new(),
            extras: Some(serde_json::json!({"client::notification": {"click": {"url": u}}})),
        };
        assert_eq!(mk("https://a.b").click_url().as_deref(), Some("https://a.b"));
        assert_eq!(mk("file:///C:/Windows/calc.exe").click_url(), None);
    }
}
