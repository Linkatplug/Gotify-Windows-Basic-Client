//! Notifications toast natives Windows (WinRT) : centre de notifications, Ne pas déranger,
//! réglages par appli dans Paramètres Windows > Notifications.

use std::path::Path;

use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastNotifier};
use windows::core::HSTRING;

use crate::config::Delivery;
use crate::sys;

pub struct Notifier {
    inner: Option<ToastNotifier>,
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { s.chars().take(max - 1).collect::<String>() + "…" }
}

pub struct Toast<'a> {
    pub title: &'a str,
    pub body: &'a str,
    pub app_name: &'a str,
    pub icon: Option<&'a Path>,
    pub launch: &'a str,
    pub tag: &'a str,
    pub group: &'a str,
    pub delivery: Delivery,
}

impl Notifier {
    pub fn new() -> Self {
        let inner = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(sys::AUMID))
            .map_err(|e| sys::log(&format!("notifier: {e}")))
            .ok();
        Self { inner }
    }

    /// `None` si Windows autorise l'affichage, sinon la raison du blocage.
    pub fn blocked_reason(&self) -> Option<&'static str> {
        use windows::UI::Notifications::NotificationSetting as S;
        let setting = self.inner.as_ref()?.Setting().ok()?;
        match setting {
            S::Enabled => None,
            S::DisabledForUser => Some(k!("Les notifications Windows sont désactivées pour votre session")),
            S::DisabledForApplication => Some(k!("Les notifications de Gotify Lite sont désactivées dans Windows")),
            S::DisabledByGroupPolicy => Some(k!("Les notifications sont désactivées par une stratégie de groupe")),
            S::DisabledByManifest => Some(k!("Notifications refusées par Windows")),
            _ => Some(k!("Notifications bloquées par Windows")),
        }
    }

    pub fn build_xml(t: &Toast) -> String {
        let d = t.delivery;
        let scenario = if d.sticky { r#" scenario="reminder""# } else { "" };
        let image = t
            .icon
            .map(|p| format!(r#"<image placement="appLogoOverride" hint-crop="circle" src="{}"/>"#, esc(&p.display().to_string())))
            .unwrap_or_default();
        let audio = if d.sound { "" } else { r#"<audio silent="true"/>"# };
        let actions = if d.sticky {
            format!(
                r#"<actions><action content="{}" activationType="protocol" arguments="{}"/><action content="{}" activationType="system" arguments="dismiss"/></actions>"#,
                esc(t!("Ouvrir")),
                esc(t.launch),
                esc(t!("Fermer"))
            )
        } else {
            String::new()
        };
        format!(
            r#"<toast launch="{launch}" activationType="protocol"{scenario}><visual><binding template="ToastGeneric"><text hint-maxLines="2">{title}</text><text>{body}</text>{image}<text placement="attribution">{app}</text></binding></visual>{audio}{actions}</toast>"#,
            launch = esc(t.launch),
            title = esc(&truncate(t.title, 120)),
            body = esc(&truncate(t.body, 600)),
            app = esc(t.app_name),
        )
    }

    pub fn show(&self, t: &Toast) {
        let Some(notifier) = &self.inner else { return };
        let r = (|| -> windows::core::Result<()> {
            let xml = XmlDocument::new()?;
            xml.LoadXml(&HSTRING::from(Self::build_xml(t)))?;
            let toast = ToastNotification::CreateToastNotification(&xml)?;
            toast.SetSuppressPopup(!t.delivery.popup)?;
            toast.SetTag(&HSTRING::from(truncate(t.tag, 64)))?;
            toast.SetGroup(&HSTRING::from(truncate(t.group, 64)))?;
            notifier.Show(&toast)
        })();
        if let Err(e) = r {
            sys::log(&format!("toast: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_is_escaped() {
        let t = Toast {
            title: "a<b>&\"c\"",
            body: "x\u{1}y",
            app_name: "App",
            icon: None,
            launch: "gotify-lite:open",
            tag: "1",
            group: "1",
            delivery: Delivery { popup: true, sound: false, sticky: true },
        };
        let x = Notifier::build_xml(&t);
        assert!(x.contains("a&lt;b&gt;&amp;&quot;c&quot;"));
        assert!(x.contains("<text>xy</text>"));
        assert!(x.contains(r#"<audio silent="true"/>"#));
        assert!(x.contains(r#"scenario="reminder""#));
    }
}
