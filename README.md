<p align="center">
  <img src="assets/logo.png" alt="FreeFlix" width="200">
</p>

<h1 align="center">FreeFlix</h1>

<p align="center">
  <strong>Films, séries, animes et matchs. Sans compte, sans pub, sans abonnement.</strong><br>
  Une application pour Linux, Windows, macOS et Android, et un client terminal.
</p>

<p align="center">
  <em>Movies, series, anime and live matches. No account, no ads, no subscription.<br>
  French and English, on Linux, Windows, macOS, Android and in your terminal.</em>
</p>

<p align="center">
  <a href="https://github.com/freedy237/freeflix-cli/releases/tag/app-v0.9.0">
    <img src="https://img.shields.io/badge/Application-0.9.0%20preview-E8B44A?style=for-the-badge" alt="FreeFlix App 0.9.0 preview">
  </a>
  <a href="https://github.com/freedy237/freeflix-cli/releases/tag/v3.2.0">
    <img src="https://img.shields.io/badge/Terminal-3.2.0-E8B44A?style=for-the-badge" alt="FreeFlix CLI 3.2.0">
  </a>
</p>

<p align="center">
  <a href="https://github.com/freedy237/freeflix-cli/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/freedy237/freeflix-cli/ci.yml?style=flat-square" alt="CI">
  </a>
  <a href="https://github.com/freedy237/freeflix-cli/stargazers">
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
  <a href="docs/demo.mp4"><img src="docs/demo.webp" alt="FreeFlix en action : accueil, recherche, lecteur, téléchargements et programme" width="800"></a>
</p>

<p align="center">
  <a href="docs/demo.mp4">Voir la vidéo en haute qualité</a>
</p>

## Installer

| Système | Fichier à prendre dans la [version 0.9.0](https://github.com/freedy237/freeflix-cli/releases/tag/app-v0.9.0) |
| --- | --- |
| Android 7 ou plus récent | `app-release.apk` |
| Windows | `freeflix-app-0.9.0-windows-x86_64-setup.exe` |
| macOS (Apple Silicon) | `freeflix-app-0.9.0-macos-arm64.dmg` |
| Debian, Ubuntu | `freeflix-app_0.9.0-1_amd64.deb` |
| Fedora | `freeflix-app-0.9.0-1.x86_64.rpm` |
| Terminal | `uv tool install --upgrade freeflix-cli` |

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

| Application desktop — **0.9.0 preview** | Terminal — **CLI 3.2.0** |
| --- | --- |
| Six sources sélectionnables et mémorisées | Les dix sources du terminal |
| Fiches : synopsis, genres, année, casting, saisons, langues | Menu TUI complet, VF/VOSTFR/VO |
| Recherche, filtres, affiches | Posters sixel, iTerm2 ou chafa |
| Lecture HLS/MP4, qualité, sous-titres, reprise | mpv/VLC, qualité, sous-titres, reprise |
| AniList : continuer, tendances, progression | AniList : continuer, progression |
| Statistiques et nouveaux épisodes | Statistiques et notifications quotidiennes |
| Programme des animes, matchs, téléchargements par saison | Téléchargements, torrents Nyaa, Live TV |

### L’application, en images

![Accueil de FreeFlix App 0.9.0](docs/screenshots/home.webp)

![Recherche multi-sources avec filtres et affiches](docs/screenshots/search_results.webp)

![Programme : animes de la semaine et matchs](docs/screenshots/schedule.webp)

L’application **0.9.0** est une refonte complète :

- **Interface** : l’affiche éclaire la page, menu étroit, rangées pleine
  largeur, notes sur les affiches, changement d’onglet immédiat.
- **Programme** : les animes de la semaine, jour par jour, et les matchs en
  direct avec leurs chaînes.
- **Lecteur** : qualités de tous les lecteurs réunies, relève silencieuse,
  passer l’intro et le générique, liste des épisodes, miniature, gestes sur
  téléphone.
- **Téléchargements** : saison entière, qualité au choix ou la plus proche,
  reprise après une coupure ou une fermeture, fichiers rangés par série.
- **Langues** : interface et contenus en français ou en anglais, choisis
  séparément.
- **Suivi** : prévenu quand un épisode ou une saison sort vraiment.

### Le terminal, en image

![Interface TUI de FreeFlix CLI 3.2.0](docs/screenshots/cli.webp)

Le CLI **3.2.0** est le client historique : TUI complète, téléchargements
(torrents inclus), Live TV, Anime4K, diagnostic `freeflix --doctor` et
notifications de nouveaux épisodes.

## Les versions en détail

- **Application 0.9.0 (préversion)** :
  [release app-v0.9.0](https://github.com/freedy237/freeflix-cli/releases/tag/app-v0.9.0).
  Linux `.deb` et `.rpm` (amd64), Windows `.exe` (x86_64), macOS `.dmg` (Apple
  Silicon) et Android `.apk` (préversion). Le RPM dépend de `gtk3`,
  `mpv-libs`, `ffmpeg` et `yt-dlp` (RPM Fusion pour `mpv-libs`/`ffmpeg`).
- **CLI 3.2.0** :
  [release v3.2.0](https://github.com/freedy237/freeflix-cli/releases/tag/v3.2.0)
  ou [PyPI](https://pypi.org/project/freeflix-cli/).

```bash
uv tool install --upgrade freeflix-cli
# puis
freeflix
```

Les paquets de l’application s’installent sans commande. Les installateurs
Windows et macOS ne sont pas signés : SmartScreen ou Gatekeeper demandent une
confirmation. L’application est une préversion ; le CLI reste le client le plus
complet, en particulier pour les torrents.

## Une seule mémoire

Les deux clients utilisent :

```text
~/.local/share/AutoFlixCLI/progress.json
```

Historique, reprises, séries suivies, réglages, jeton AniList et journal des
visionnages y sont partagés. Regarder un épisode dans le terminal puis ouvrir
l’application ne crée pas deux historiques. Aucun compte FreeFlix n’est créé et
aucune télémétrie n’est envoyée.

## Comment ça marche

- **Rust** : `freeflix-sources` interroge les dix catalogues et
  `freeflix-resolver` transforme les pages de lecteurs en flux lisibles.
- **Flutter** : interface Cinéma Noir, lecteur `media_kit`/libmpv, téléchargements
  et pont `flutter_rust_bridge` vers le noyau Rust.
- **CLI Python** : TUI Rich, appels aux mêmes sources, repli Python si
  l’extension Rust n’est pas installée, lancement de mpv ou VLC.
- **WezTerm** : terminal embarqué dans les paquets natifs pour les posters
  sixel, les Nerd Fonts et le rendu graphique.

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

## Ce que FreeFlix défend

- Gratuit, sans publicité, sans compte et sans télémétrie.
- Le terminal n’est pas un mode dégradé : c’est le client d’origine.
- FreeFlix ne stocke aucun média : il cherche et lit des liens publics de sites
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

FreeFlix est un outil de recherche automatisé, pas un hébergeur. Il affiche des
liens et des métadonnées provenant de sites tiers indépendants et n’héberge
aucun média. L’utilisateur reste responsable du respect des lois de son pays.
Les ayants droit doivent s’adresser aux hébergeurs concernés. Projet proposé à
des fins éducatives.

## Licence

GNU General Public License v3.0 — voir [LICENSE](./LICENSE).

## Participer

Une idée, une source en panne, un bug ? Ouvre une
[issue](https://github.com/freedy237/freeflix-cli/issues). Si FreeFlix te sert,
une étoile aide les autres à le trouver.

<sub>Film montré dans la démonstration : *Sintel*, © Blender Foundation,
[CC BY 3.0](https://creativecommons.org/licenses/by/3.0/),
[durian.blender.org](https://durian.blender.org).</sub>
