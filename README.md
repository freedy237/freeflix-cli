<p align="center">
  <img src="assets/logo.png" alt="FreeFlix CLI" width="200">
</p>

<h1 align="center">FreeFlix CLI App · FreeFlix CLI</h1>

<p align="center">
  <strong>Films, séries, animes et matchs. Sans compte, sans pub, sans abonnement.</strong><br>
  <strong>FreeFlix CLI App</strong>, l’application pour Linux, Windows, macOS, Android et iPhone.<br>
  <strong>FreeFlix CLI</strong>, la version pour le terminal.
</p>

<p align="center">
  <em>Movies, series, anime and live matches. No account, no ads, no subscription.<br>
  French and English, on Linux, Windows, macOS, Android, iPhone and in your terminal.</em>
</p>

<p align="center">
  <a href="https://markitchi.github.io/freeflix-cli/"><strong>Site web · Website</strong></a>
</p>

<p align="center">
  <a href="https://github.com/freedy237/freeflix-cli/releases/tag/app-v3.3.4">
    <img src="https://img.shields.io/badge/FreeFlix_CLI_App-3.3.4-E8B44A?style=for-the-badge" alt="FreeFlix CLI App 3.3.4">
  </a>
  <a href="https://pypi.org/project/freeflix-cli/">
    <img src="https://img.shields.io/badge/FreeFlix_CLI-3.3.4-E8B44A?style=for-the-badge" alt="FreeFlix CLI 3.3.4">
  </a>
</p>

<p align="center">
  <a href="https://github.com/freedy237/freeflix-cli/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/freedy237/freeflix-cli/ci.yml?style=flat-square" alt="CI">
  </a>
  <a href="https://github.com/freedy237/freeflix-cli">
    <img src="https://img.shields.io/github/stars/freedy237/freeflix-cli?style=flat-square&color=E8B44A" alt="Étoiles">
  </a>
  <a href="https://github.com/freedy237/freeflix-cli/releases">
    <img src="https://img.shields.io/github/downloads/freedy237/freeflix-cli/total?style=flat-square" alt="Téléchargements">
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/Licence-GPLv3-blue?style=flat-square" alt="Licence GPL v3">
  </a>
</p>

<p align="center">
  <a href="docs/demo.mp4"><img src="docs/demo.webp" alt="FreeFlix CLI App en action : accueil, recherche, lecteur, téléchargements et programme" width="800"></a>
</p>

<p align="center">
  <a href="docs/demo.mp4">Voir la vidéo en haute qualité</a>
</p>

## Installer

**FreeFlix CLI App** se télécharge, **FreeFlix CLI** s’installe avec une commande.

| Système | Fichier à prendre dans la [version 3.3.4](https://github.com/freedy237/freeflix-cli/releases/tag/app-v3.3.4) |
| --- | --- |
| Android 7 ou plus récent | `app-release.apk` |
| Windows | `freeflix-app-3.3.4-windows-x86_64-setup.exe` |
| macOS (Apple Silicon) | `freeflix-app-3.3.4-macos-arm64.dmg` |
| Debian, Ubuntu | `freeflix-app_3.3.4-1_amd64.deb` |
| Fedora | `freeflix-app-3.3.4-1.x86_64.rpm` |
| iPhone, iPad (iOS 15 ou plus récent) | `freeflix-app-3.3.4-ios.ipa` ([mode d’emploi](packaging/app-ios/LIRE-MOI.md)) |
| Windows 11 ARM, Linux ARM | [version ARM](https://github.com/freedy237/freeflix-cli/releases/tag/arm-v3.3.4) |
| Terminal (**FreeFlix CLI**) | `uv tool install --upgrade freeflix-cli` |

## Sur téléphone

![Accueil, fiche, programme et téléchargements sur téléphone](docs/screenshots/phone.webp)

Gestes pour le son, la luminosité et l’avance, image dans l’image, et des
téléchargements qui continuent écran éteint.

## Dans le terminal

<p align="center">
  <a href="docs/demo-cli.mp4"><img src="docs/demo-cli.webp" alt="FreeFlix CLI en action : ouverture, recherche avec images et planning" width="800"></a>
</p>

```bash
uv tool install --upgrade freeflix-cli
freeflix
```

Les mêmes sources, le même historique, et les images directement dans le
terminal. [Voir la vidéo en haute qualité](docs/demo-cli.mp4).

## Deux façons de regarder

| **FreeFlix CLI App 3.3.4** | **FreeFlix CLI 3.3.4** |
| --- | --- |
| Six sources sélectionnables et mémorisées | Les dix sources du terminal |
| Fiches : synopsis, genres, année, casting, saisons, langues | Menu TUI complet, VF/VOSTFR/VO |
| Recherche, filtres, affiches | Posters sixel, iTerm2 ou chafa |
| Lecture HLS/MP4, qualité, sous-titres, reprise | mpv/VLC, qualité, sous-titres, reprise |
| AniList : continuer, tendances, progression | AniList : continuer, progression |
| Statistiques et nouveaux épisodes | Statistiques et notifications quotidiennes |
| Programme des animes, matchs, téléchargements par saison | Téléchargements, torrents Nyaa, Live TV |

### L’application, en images

![Accueil de FreeFlix CLI App 3.3.4](docs/screenshots/home.webp)

![Recherche multi-sources avec filtres et affiches](docs/screenshots/search_results.webp)

![Programme : animes de la semaine et matchs](docs/screenshots/schedule.webp)

**FreeFlix CLI App 3.3.4** est la version stable de l’application :

- **Programme** : les animes de la semaine, jour par jour, avec un rappel à
  l’heure de l’épisode, et les matchs en direct, à venir et terminés.
- **Direct** : les qualités proposées sont mesurées sur l’image réelle, et on en
  change sans quitter le match.
- **Chaînes** : la télé en direct du monde entier, par thème et par pays, avec
  tes chaînes favorites.
- **Sur la télé** : Chromecast, télés DLNA, ou le navigateur de la télé.
- **Lecteur** : qualités de tous les lecteurs réunies, relève silencieuse,
  passer l’intro et le générique, liste des épisodes, gestes sur téléphone.
  Quand tous les lecteurs d’un épisode sont morts, il est cherché sur une autre
  source, dans la même langue.
- **Langues** : interface et contenus en français ou en anglais. Un anime est
  reconnu sous tous ses noms, et la version choisie (VF, VOSTFR, doublé ou
  sous-titré anglais) reste la même d’un épisode à l’autre.
- **Téléchargements** : saison entière, qualité au choix ou la plus proche,
  sous-titres, reprise après une coupure, fichiers rangés par série. Un épisode
  en échec est cherché ailleurs, puis retenté tout seul plus tard.
- **Suivi** : épisodes vus inscrits sur AniList, même hors connexion, et
  notification quand un épisode ou une saison sort vraiment.
- **Suggestions** : « Pour toi », d’après ce qui a été regardé.
- **Historique** : partagé avec le terminal, sauvegardé chaque jour, et
  transportable d’un appareil à l’autre par un fichier.
- **Mises à jour** : téléchargées et vérifiées dans l’application.
- **Android TV** : utilisable à la télécommande.

### Le terminal, en image

![Interface TUI de FreeFlix CLI 3.3.4](docs/screenshots/cli.webp)

**FreeFlix CLI 3.3.4** est le client historique : TUI complète, téléchargements
(torrents inclus), Live TV, Anime4K, diagnostic `freeflix --doctor` et
notifications de nouveaux épisodes.

## Les versions en détail

- **FreeFlix CLI App 3.3.4** :
  [release app-v3.3.4](https://github.com/freedy237/freeflix-cli/releases/tag/app-v3.3.4).
  Linux `.deb` et `.rpm` (amd64), Windows `.exe` (x86_64), macOS `.dmg` (Apple
  Silicon), Android `.apk` et iPhone `.ipa`. Windows et Linux sur processeur ARM :
  [release arm-v3.3.4](https://github.com/freedy237/freeflix-cli/releases/tag/arm-v3.3.4). Le RPM dépend de `gtk3`,
  `mpv-libs`, `ffmpeg` et `yt-dlp` (RPM Fusion pour `mpv-libs`/`ffmpeg`).
- **FreeFlix CLI 3.3.4** :
  sur [PyPI](https://pypi.org/project/freeflix-cli/). Il s’installe seulement par
  commande :

```bash
uv tool install --upgrade freeflix-cli
# puis
freeflix
```

Les paquets de l’application s’installent sans commande. Les installateurs
Windows et macOS ne sont pas signés : SmartScreen ou Gatekeeper demandent une
confirmation. L’application est surtout essayée sous Linux et Android : sous
Windows et macOS, les [retours](https://github.com/freedy237/freeflix-cli/issues)
sont bienvenus. Le CLI reste le client le plus complet pour les torrents.

## Une seule mémoire

Les deux clients utilisent :

```text
~/.local/share/AutoFlixCLI/progress.json
```

Historique, reprises, séries suivies, réglages, jeton AniList et journal des
visionnages y sont partagés. Regarder un épisode dans le terminal puis ouvrir
l’application ne crée pas deux historiques. Aucun compte FreeFlix CLI n’est créé et
aucune télémétrie n’est envoyée.

## Comment ça marche

- **Rust** : `freeflix-sources` interroge les dix catalogues et
  `freeflix-resolver` transforme les pages de lecteurs en flux lisibles.
- **Flutter** : interface Cinéma Noir, lecteur `media_kit`/libmpv, téléchargements
  et pont `flutter_rust_bridge` vers le noyau Rust.
- **CLI Python** : TUI Rich, appels aux mêmes sources, repli Python si
  l’extension Rust n’est pas installée, lancement de mpv ou VLC.
- **WezTerm** : la fenêtre de FreeFlix CLI avec `freeflix --app`, pour les
  posters sixel et les Nerd Fonts.

## Développer

```bash
git clone https://github.com/freedy237/freeflix-cli.git
cd freeflix-cli

cargo test --workspace

source scripts/flutter-env.sh
cd apps/freeflix_app
flutter analyze
flutter test
flutter build linux --release
```

Le guide de l’application est dans
[apps/freeflix_app/README.md](apps/freeflix_app/README.md). Le rendu Linux de
`media_kit_video` est épinglé sur un correctif EGL Flutter 3.38+ ; cette
dépendance pourra être retirée quand le correctif sera publié sur pub.dev.

## Ce que FreeFlix CLI défend

- Gratuit, sans publicité, sans compte et sans télémétrie.
- Le terminal n’est pas un mode dégradé : c’est le client d’origine.
- FreeFlix CLI ne stocke aucun média : il cherche et lit des liens publics de sites
  tiers. Une source peut tomber ou bloquer ; `freeflix --doctor` aide à faire la
  différence entre un problème local et un problème amont.

## Crédits

Merci à **WezTerm** (Wez Furlong), **autoflix-cli** (PaulExplorer),
**mpv/VLC/FFmpeg/yt-dlp/aria2**, **Anime4K** (bloc97), **ModernZ**, **thumbfast**,
**ImageMagick/chafa**, **Rich/readchar**, **Nerd Fonts**, **AniList**,
**OpenSubtitles**, **Flutter**, **Rust**, **media_kit** et
**flutter_rust_bridge**. Le projet est maintenu par
[@freedy237](https://github.com/freedy237).

## Avertissement

FreeFlix CLI est un outil de recherche automatisé, pas un hébergeur. Il affiche des
liens et des métadonnées provenant de sites tiers indépendants et n’héberge
aucun média. L’utilisateur reste responsable du respect des lois de son pays.
Les ayants droit doivent s’adresser aux hébergeurs concernés. Projet proposé à
des fins éducatives.

## Licence

GNU General Public License v3.0 — voir [LICENSE](./LICENSE).

## Faire un don

FreeFlix est gratuit et sans publicité. Pour soutenir le projet, contacte
l’administrateur du [groupe WhatsApp](https://chat.whatsapp.com/LyTdU2JKv6ZDSAox0MC9Uh).
Le même bouton se trouve dans l’application, page Réglages.

## Participer

Une idée, une source en panne, un bug ? Ouvre une
[issue](https://github.com/freedy237/freeflix-cli/issues). Si FreeFlix CLI te sert,
une étoile aide les autres à le trouver.

<sub>Film montré dans la démonstration : *Sintel*, © Blender Foundation,
[CC BY 3.0](https://creativecommons.org/licenses/by/3.0/),
[durian.blender.org](https://durian.blender.org).</sub>
