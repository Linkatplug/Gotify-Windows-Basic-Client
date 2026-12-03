## Gotify Lite 2.1.1 — fixes

### Fixed
- Connection errors now follow a language change right away (they were kept in the previous language until the next reconnect)
- The DNS error message is translated
- Tray tooltip: the "notifications blocked by Windows" warning no longer hides the do-not-disturb countdown or the "notifications off" line
- Dates of messages older than 30 days use the order of the chosen language (e.g. "Mar 12, 2026" in English)
- Gotify Lite could quit right after being restarted if the stop signal of a previous instance was still pending
- The last-read message id could be overwritten when the connection was established, which could skip the catch-up of missed messages
- Translation tests now also cover the tray menu and the Windows blocking messages

### Install
Download `gotify-lite.exe` below and run it. To update, quit Gotify Lite from the tray icon and replace the executable: your settings are kept.
The executable isn't code-signed: SmartScreen may ask you to click *More info → Run anyway*.

---

**Corrections (FR)** : erreurs de connexion traduites dès le changement de langue, message DNS traduit, infobulle qui n'efface plus le silence, dates selon la langue, redémarrage du service fiabilisé, rattrapage des messages manqués fiabilisé.
