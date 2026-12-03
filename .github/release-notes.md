## Gotify Lite 2.0.0 — réécriture complète

Nouveau client, écrit en Rust : **un seul `.exe` (~6 Mo), sans .NET ni installation**.
Le service de fond consomme environ 7 Mo de mémoire ; la fenêtre n'est chargée que lorsqu'elle est ouverte.

### Nouveautés
- Notifications **natives** Windows (centre de notifications, Ne pas déranger, réglages par appli), avec l'icône de l'application Gotify
- Seuils de priorité : ignorer / discret / bannière / persistante
- **Silence** (30 min à indéfini), **heures calmes**, coupure par application, seuil qui passe malgré le silence
- Reconnexion automatique (y compris après veille) et **rattrapage des messages manqués**
- Historique : recherche, filtre par appli, suppression, icônes et images jointes
- Démarrage avec Windows, thème Système / Clair / Sombre, taille de fenêtre mémorisée
- Dossier des données modifiable avec migration
- Token chiffré (DPAPI), TLS natif Windows
- Nouveau logo

### Installation
Téléchargez `gotify-lite.exe` ci-dessous et lancez-le. L'exécutable n'est pas signé : SmartScreen peut demander
*Informations complémentaires → Exécuter quand même*. Il vous faut un token **client** Gotify (Clients → Créer un client).

Les réglages de la v1 ne sont pas repris : saisissez de nouveau l'URL et le token.
