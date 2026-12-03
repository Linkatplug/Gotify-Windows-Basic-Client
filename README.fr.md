<p align="center">
  <img src="docs/logo.png" width="120" alt="Gotify Lite">
</p>

<h1 align="center">Gotify Lite</h1>

<p align="center"><a href="README.md">English</a> · <b>Français</b></p>

<p align="center">
  Client <a href="https://gotify.net">Gotify</a> léger pour Windows 10/11 : icône dans la zone de notification,
  notifications <b>natives</b> Windows, historique des messages, mode silence, thème clair/sombre.
</p>

<p align="center">
  <a href="https://github.com/Linkatplug/Gotify-Windows-Basic-Client/releases/latest"><b>⬇ Télécharger gotify-lite.exe</b></a>
</p>

Un seul `.exe` d'environ 6 Mo, **sans installation ni runtime** (ni .NET ni Python).

| Messages | Paramètres |
|---|---|
| ![Messages](docs/ui_messages_fr.png) | ![Paramètres](docs/ui_settings_fr.png) |

## Léger

| | Mémoire mesurée |
|---|---|
| Service de fond (icône + connexion temps réel) | **≈ 7 Mo**, ~0 % CPU au repos |
| Fenêtre messages/réglages | ≈ 130 Mo, **seulement quand elle est ouverte** |

La fenêtre tourne dans un processus séparé, lancé au clic sur l'icône et libéré dès sa fermeture.
Le service de fond ne charge aucun moteur graphique.

## Fonctions

**Réception**
- Temps réel par WebSocket, reconnexion automatique (1 s → 60 s) et après une sortie de veille.
- Messages manqués pendant une coupure notifiés à la reconnexion (résumé au-delà de 3).

**Notifications Windows natives**
- Centre de notifications, *Ne pas déranger*, réglages par appli dans *Paramètres → Système → Notifications → Gotify Lite*.
- Icône de l'application Gotify d'origine ; clic → ouvre l'URL `client::notification.click.url` (http/https) ou la fenêtre.
- Priorités : ignorer en dessous de *N*, bannière à partir de *N* (sinon discret dans le centre de notifications),
  notification persistante à partir de *N*.
- Bouton « Envoyer une notification de test ».

**Silence**
- 30 min / 1 h / 4 h / jusqu'à demain 8 h / indéfiniment, depuis le menu de l'icône ou les réglages.
- Heures calmes quotidiennes, et seuil de priorité qui passe malgré le silence.
- Couper une application Gotify précise (clic droit dans la liste, ou réglages).
- L'icône change d'aspect : couleur = connecté, gris = déconnecté, pastille orange = silence.

**Fenêtre**
- Historique : recherche, filtre par appli, suppression d'un message, d'une appli ou de tout (sur le serveur).
- Icônes des applications et images jointes (`client::notification.bigImageUrl`), désactivables.
- Interface en français, anglais, néerlandais, allemand et espagnol (langue de Windows par défaut, modifiable dans *Paramètres → Général*).
- Thème Système / Clair / Sombre ; taille, position et état maximisé mémorisés.
- Coller (Ctrl+V ou bouton 📋) l'URL et le token.

**Système**
- Démarrage avec Windows (sans droits admin).
- Dossier des données modifiable, avec migration automatique des fichiers existants.
- Token chiffré avec DPAPI (utilisable uniquement par votre session Windows).
- TLS natif Windows (SChannel) : les autorités de certification installées dans Windows sont reconnues.
- Signale quand Windows bloque les notifications, avec un bouton vers le bon réglage.

## Démarrer

1. Téléchargez [`gotify-lite.exe`](https://github.com/Linkatplug/Gotify-Windows-Basic-Client/releases/latest)
   et placez-le où vous voulez (par ex. `%LOCALAPPDATA%\Programs\GotifyLite\`).
   L'exécutable n'est pas signé : au premier lancement, Windows SmartScreen peut demander
   *Informations complémentaires → Exécuter quand même*.
2. Lancez-le : les réglages s'ouvrent.
3. Dans l'interface web Gotify : **Clients → Créer un client**, copiez le token (*client*, pas *application*).
4. Collez l'URL et le token, puis **Enregistrer et connecter**. Cochez *Lancer au démarrage de Windows* si besoin.

Clic gauche sur l'icône : fenêtre. Clic droit : silence, activer/désactiver, paramètres, reconnecter, quitter.

### Données

Par défaut : `%APPDATA%\GotifyLite\config.json` (réglages) et `%LOCALAPPDATA%\GotifyLite\`
(état, icônes, journal, fenêtre). Un dossier personnalisé (*Paramètres → Dossier des données*) regroupe tout.

### Désinstaller

Décochez *Lancer au démarrage de Windows*, quittez depuis l'icône, puis supprimez l'exécutable et le dossier des données.

## Compiler

Prérequis : [Rust](https://rustup.rs) (stable, cible MSVC).

```powershell
cargo build --release   # target\release\gotify-lite.exe
cargo test
```

Chaque étiquette `v*` poussée déclenche la GitHub Action qui compile et publie l'exécutable dans une release.

## Architecture

| Fichier | Rôle |
|---|---|
| `src/daemon.rs` | Icône, menu, boucle Win32, thread WebSocket, rattrapage |
| `src/ui.rs` | Fenêtre egui (messages + réglages) |
| `src/gotify.rs` | API REST (ureq) + flux WebSocket (tungstenite) |
| `src/notify.rs` | Notifications toast WinRT |
| `src/config.rs` | Réglages + règle de décision (`Config::decide`) |
| `src/sys.rs` | Registre, DPAPI, dossier des données, instance unique, dates |
| `src/i18n.rs` | Traductions (fr, en, nl, de, es) et détection de la langue |
| `src/icon.rs` | Icônes incluses dans le binaire |
| `build.rs` | Génère les icônes (zone de notification, fenêtre, .ico) depuis `assets/logo.jpg` |

## Historique

La version 1 (C# / WPF) est disponible dans l'historique git et les anciennes releases.
La version 2 est une réécriture complète en Rust.

## Licence

MIT
