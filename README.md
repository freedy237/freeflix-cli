<p align="center">
  <img src="assets/logo.png" alt="FreeFlix" width="200">
</p>

<h1 align="center">FreeFlix 🍿</h1>

<p align="center">
  <em>Le streaming, sans abonnement — dans une application de bureau<br>et dans le terminal.</em>
</p>

<p align="center">
  <a href="https://github.com/freedy237/freeflix-cli/releases/tag/app-v0.9.0">
    <img src="https://img.shields.io/badge/App-0.9.0%20preview-E8B44A?style=flat-square" alt="FreeFlix App 0.9.0 preview">
  </a>
  <a href="https://github.com/freedy237/freeflix-cli/releases/tag/v3.1.5">
    <img src="https://img.shields.io/badge/CLI-3.1.5-E8B44A?style=flat-square" alt="FreeFlix CLI 3.1.5">
  </a>
  <a href="https://github.com/freedy237/freeflix-cli/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/freedy237/freeflix-cli/ci.yml?style=flat-square" alt="CI">
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/Licence-GPLv3-blue?style=flat-square" alt="Licence GPL v3">
  </a>
</p>

---

FreeFlix est né dans le terminal et n’a jamais quitté l’idée de départ :
regarder des films, des séries et des animes sans compte, sans publicité et
sans abonnement. Le client terminal **FreeFlix CLI 3.1.5** reste le client de
référence ; l’application Flutter **0.9.0** apporte la même expérience dans une
vraie fenêtre de bureau.

Les deux clients partagent la même mémoire : historique, reprises, suivis,
langues, qualité de téléchargement, jeton AniList et statistiques vivent dans
le même fichier local.

## Deux façons de regarder

| Application desktop — **0.9.0 preview** | Terminal — **CLI 3.1.5** |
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

![Interface TUI de FreeFlix CLI 3.1.5](docs/screenshots/cli.webp)

Le CLI **3.1.5** est le client historique : TUI complète, téléchargements
(torrents inclus), Live TV, Anime4K, diagnostic `freeflix --doctor` et
notifications de nouveaux épisodes.

## Télécharger

- **Application 0.9.0 (préversion)** :
  [release app-v0.9.0](https://github.com/freedy237/freeflix-cli/releases/tag/app-v0.9.0).
  Linux `.deb` et `.rpm` (amd64), Windows `.exe` (x86_64), macOS `.dmg` (Apple
  Silicon) et Android `.apk` (préversion). Le RPM dépend de `gtk3`,
  `mpv-libs`, `ffmpeg` et `yt-dlp` (RPM Fusion pour `mpv-libs`/`ffmpeg`).
- **CLI 3.1.5** :
  [release v3.1.5](https://github.com/freedy237/freeflix-cli/releases/tag/v3.1.5)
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
