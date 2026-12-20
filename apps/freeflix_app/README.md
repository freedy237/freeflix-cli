# FreeFlix App (Flutter + Rust)

L’application de bureau FreeFlix : une interface Cinéma Noir pour les mêmes
dix sources que le terminal, avec un noyau Rust partagé et un lecteur
`media_kit`/libmpv. Version actuelle : **0.2.0 preview**.

## Fonctionnalités

- **Recherche** : Anime-Sama, French-Stream, Coflix, HiAnime, GoldenAnime,
  French-Manga, GoldenMS, Papystreaming, YTS et Nyaa, en parallèle.
- **Fiches** : synopsis, genres, année, casting, réalisation, affiches,
  saisons, langues et choix de lecteur.
- **Lecture** : HLS/MP4, bascule automatique entre lecteurs, qualité,
  sous-titres, reprise, épisode suivant.
- **AniList** : connexion du compte, rail « Continuer depuis AniList »,
  tendances et synchronisation de progression.
- **Ma liste** : historique, reprises et séries suivies, partagés avec le CLI.
- **Statistiques** : journal `watch_events` partagé avec le terminal.
- **Nouveaux épisodes** : scan des séries Anime-Sama de l’historique.
- **Téléchargements** : file persistante, pause/reprise, qualité par défaut.
- **Live TV**, notifications et réglages.

## Installer

Télécharger la préversion **0.2.0** ou les suivantes sur la page
[App releases](https://github.com/freedy237/freeflix-cli/releases).

- Linux : `.deb` et `.rpm` (amd64)
- Windows : installateur `.exe` (x86_64)
- macOS : `.dmg` (Apple Silicon)
- Android : `.apk` de préversion

Les paquets ne demandent aucune commande. Les données partagées avec le CLI
restent dans `~/.local/share/AutoFlixCLI/progress.json`.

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

Après modification de `rust/src/api/*.rs` :

```bash
flutter_rust_bridge_codegen generate
```

Le rendu Linux de `media_kit_video` est épinglé sur un correctif EGL Flutter
3.38+ dans `pubspec.yaml` ; à retirer lorsque le correctif sera publié sur
pub.dev.

Voir le [README principal](../../README.md) pour l’installation, le CLI et les
captures.
