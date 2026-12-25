# FreeFlix CLI App (Flutter + Rust)

FreeFlix CLI App, pour ordinateur et téléphone : une interface Cinéma Noir pour six sources
sélectionnables du terminal, avec un noyau Rust partagé et un lecteur
`media_kit`/libmpv. Version actuelle : **3.3.1**.

## Fonctionnalités

- **Recherche** : Anime-Sama, French-Stream, Coflix, HiAnime, French-Manga et
  GoldenMS, en parallèle, avec fournisseurs sélectionnables et mémorisés.
- **Fiches** : synopsis, genres, année, casting, réalisation, affiches,
  saisons, langues et choix de lecteur.
- **Programme** : animes de la semaine et matchs en direct.
- **Lecture** : HLS/MP4, qualités de tous les lecteurs, relève automatique,
  sous-titres, reprise, passer l’intro, épisode suivant.
- **AniList** : connexion du compte, rail « Continuer depuis AniList »,
  tendances et synchronisation de progression.
- **Ma liste** : historique, reprises et séries suivies, partagés avec le CLI.
- **Statistiques** : journal `watch_events` partagé avec le terminal.
- **Nouveaux épisodes** : scan des séries Anime-Sama de l’historique.
- **Téléchargements** : épisode ou saison entière, qualité au choix, reprise
  automatique ; sur Android ils continuent écran éteint.
- **Live TV**, notifications et réglages.

## Installer

Télécharger la dernière version de l’application sur la page
[App releases](https://github.com/freedy237/freeflix-cli/releases).

- Linux : `.deb` et `.rpm` (amd64)
- Windows : installateur `.exe` (x86_64)
- macOS : `.dmg` (Apple Silicon)
- Android 7 ou plus récent : `.apk` pour téléphones 32 et 64 bits

Les paquets ne demandent aucune commande. Les données partagées avec le CLI
restent dans `~/.local/share/AutoFlixCLI/progress.json` (Linux),
`~/Library/Application Support/AutoFlixCLI` (macOS) ou
`%LOCALAPPDATA%\PaulExplorer\AutoFlixCLI` (Windows).

Compiler et installer pour soi, sous Linux : `packaging/install-app-local.sh`.

## Développer

Depuis la racine du dépôt, dans la session GNOME/Wayland :

```bash
source scripts/flutter-env.sh
scripts/run-freeflix-app.sh
```

Build seul :

```bash
source scripts/flutter-env.sh
cd apps/freeflix_app
flutter pub get
flutter analyze
flutter test
flutter build linux --release
```

### Signature Android

Android refuse une mise à jour signée par une autre clé. Sans réglage, la clé
de débogage de la machine est utilisée. Pour une clé fixe, définir
`FREEFLIX_KEYSTORE` (chemin), `FREEFLIX_KEYSTORE_PASSWORD` et
`FREEFLIX_KEY_ALIAS` ; dans GitHub Actions, les secrets
`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD` et `ANDROID_KEY_ALIAS`.

Après modification de `rust/src/api/*.rs` :

```bash
flutter_rust_bridge_codegen generate
```

Le rendu Linux de `media_kit_video` est épinglé sur un correctif EGL Flutter
3.38+ dans `pubspec.yaml` ; à retirer lorsque le correctif sera publié sur
pub.dev.

Voir le [README principal](../../README.md) pour l’installation, le CLI et les
captures.
