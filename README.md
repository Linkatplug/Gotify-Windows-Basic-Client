# Gotify Lite

Client [Gotify](https://gotify.net) léger pour Windows 10/11 : icône dans la zone de notification,
notifications **natives** Windows, historique des messages, mode silence, thème clair/sombre.

Un seul `.exe` d'environ 5 Mo, sans runtime à installer (ni .NET ni Python).

![Messages](docs/ui_messages.png)

## Pourquoi c’est léger

| | Mémoire privée mesurée |
|---|---|
| Service de fond (icône + connexion temps réel) | **≈ 6 Mo**, ~0 % CPU au repos |
| Fenêtre messages/réglages | ≈ 130 Mo, **uniquement pendant qu'elle est ouverte** |

La fenêtre tourne dans un processus séparé, lancé au clic sur l'icône et libéré dès sa fermeture.
Le service ne charge aucun moteur graphique.

## Fonctions

- **Temps réel** par WebSocket, reconnexion automatique (backoff 1 s → 60 s), détection de la sortie de veille.
- **Messages manqués** : à la reconnexion, ils sont notifiés (un résumé s'il y en a plus de 3).
- **Notifications Windows natives** : centre de notifications, *Ne pas déranger*, réglages par appli dans
  *Paramètres → Notifications → Gotify Lite*, icône de l'application Gotify d'origine, clic qui ouvre
  l'URL `client::notification.click.url` (http/https uniquement) ou la fenêtre.
- **Priorités** : ignorer en dessous de *N*, bannière à partir de *N* (sinon discret dans le centre de
  notifications), notification persistante à partir de *N*.
- **Silence** : 30 min / 1 h / 4 h / jusqu'à demain 8 h / indéfiniment (depuis le menu de l'icône),
  **heures calmes** quotidiennes, seuil de priorité qui passe malgré le silence.
- **Par application** : couper les notifications d'une appli Gotify (clic droit dans la liste ou réglages).
- **Historique** : recherche, filtre par appli, suppression d'un message, d'une appli ou de tout (sur le serveur).
- **Images** : icônes des applications Gotify et images jointes (`client::notification.bigImageUrl`) dans la fenêtre, désactivables.
- **Démarrage avec Windows** (HKCU, sans droits admin), thème **Système / Clair / Sombre**.
- **Fenêtre** : taille, position et état maximisé mémorisés.
- **Dossier des données** modifiable depuis les réglages, avec migration automatique des fichiers existants.
- **Sécurité** : token chiffré avec DPAPI (lié à votre session Windows), TLS natif Windows (SChannel,
  donc les autorités de certification installées dans Windows sont reconnues).
- Détecte quand Windows bloque les notifications et le signale, avec un bouton vers le bon réglage.

## Utilisation

1. Lancez `gotify-lite.exe`. Au premier lancement, les réglages s'ouvrent.
2. Dans Gotify (web) : **Clients → Créer un client**, copiez le token (*client*, pas *application*).
3. Collez l'URL et le token, puis **Enregistrer et connecter**.

Clic gauche sur l'icône : fenêtre. Clic droit : silence, activer/désactiver, reconnecter, quitter.

Données par défaut : `%APPDATA%\GotifyLite\config.json` (réglages) et `%LOCALAPPDATA%\GotifyLite\` (état, icônes,
journal, fenêtre). Un dossier personnalisé (Paramètres → Dossier des données) regroupe tout au même endroit.

## Compiler

```powershell
cargo build --release
```

L'exécutable est `target\release\gotify-lite.exe`. `cargo test` lance les tests unitaires
(décision de notification, heures calmes, dates, échappement XML, Markdown).

## Architecture

| Fichier | Rôle |
|---|---|
| `src/daemon.rs` | Icône, menu, boucle Win32, thread WebSocket, rattrapage |
| `src/ui.rs` | Fenêtre egui (messages + réglages) |
| `src/gotify.rs` | API REST (ureq) + flux WebSocket (tungstenite) |
| `src/notify.rs` | Toasts WinRT |
| `src/config.rs` | Réglages + règle de décision (`Config::decide`) |
| `src/sys.rs` | Registre, DPAPI, instance unique, dates |
| `src/icon.rs` | Icônes incluses dans le binaire |
| `build.rs` | Génère les icônes (tray, fenêtre, .ico) depuis `assets/logo.jpg` |

## Licence

MIT
