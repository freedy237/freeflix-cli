# FreeFlix — matrice plateformes / architectures

Document de référence : comment FreeFlix se lance et s'affiche sur chaque
système, avec le terminal retenu, le rendu des pochettes et les limites
connues. Dernière vérification : 2026-12-11 (2.8.0rc1).

## 1. Principe général

FreeFlix est une application **terminal** : pas de navigateur, pas d'Electron.
Il choisit lui-même le terminal qui donne les pochettes les plus nettes
(`freeflix --app`) et **devient** ce terminal (`exec`), pour qu'un lanceur de
bureau ne tue pas la fenêtre.

Rendu des pochettes, du meilleur au dernier recours :

| Rendu | Condition | Qualité |
|---|---|---|
| SIXEL | terminal confirmé (Konsole, foot, WezTerm) | photo |
| chafa blocs Unicode 24 bits | terminal sans sixel (VTE) | correcte |
| rien | aucun moteur | affichage texte |

## 2. Linux

| Architecture | Runners CI | Terminal préféré | Notes |
|---|---|---|---|
| x86_64 | `ubuntu-latest` | WezTerm → Konsole → foot → kitty → xterm | paquets `.rpm`, `.deb`, `.AppImage` |
| arm64 | `ubuntu-24.04-arm` (runner natif) | idem | PyInstaller ne cross-compile pas : build natif obligatoire |

Détails :

- **Wayland pur** (Fedora KDE, GNOME récent) : `DISPLAY` absent → WezTerm
  (winit) doit être forcé en `WINIT_UNIX_BACKEND=wayland`, sinon il meurt avec
  `XOpenDisplay failed`. Géré par `exec_app()`.
- **VTE** (GNOME Terminal, Ptyxis, Tilix…) : sixel **retiré** de la branche
  stable VTE en février 2025 → repli chafa, puis chafa truecolor si `COLORTERM`
  est présent.
- **Konsole / foot** : sixel par défaut, non annoncé en DA1 → détectés via
  `KONSOLE_VERSION ≥ 221200` et `TERM=foot`.
- **glibc** : le binaire gelé dépend de la glibc du runner. Un build sur une
  image récente échoue ailleurs avec
  `GLIBC_ABI_GNU2_TLS not found (required by libpython3.12.so.1.0)` — c'est ce
  qui a cassé le `.deb` de la rc2 sur Ubuntu. La CI compile donc sur
  **ubuntu-22.04** (glibc 2.35), vérifié : le binaire tourne sur Ubuntu 22.04,
  24.04, **26.04** et Debian 12.

## 3. Windows

| Architecture | Runner CI | Terminal préféré | Notes |
|---|---|---|---|
| x86_64 | `windows-latest` | WezTerm (sixel) → Windows Terminal | `.exe` unique PyInstaller |
| arm64 | `windows-11-arm` (runner natif) | **Windows Terminal** (`wt.exe`) → WezTerm | voir ci-dessous |

Détails :

- **WezTerm n'a pas de build ARM64 natif** (le x64 tourne sous émulation) ;
  Windows Terminal, lui, est natif ARM64 et supporte sixel → l'ordre des
  terminaux est inversé sur cette architecture.
- **Windows Terminal** : sixel depuis la 1.22, mais **désactivé par défaut** et
  selon les versions en *Preview* → `--doctor` le signale.
- **`.exe` non signé** : pas de certificat Authenticode (payant) → SmartScreen
  affiche un avertissement au premier lancement, expliqué dans
  `README-install.txt` (2 clics). Le SHA256 est publié.
- **PyInstaller arm64** : nécessite un interpréteur Python arm64 → runner natif.

## 4. macOS

| Architecture | Runner CI | Terminal préféré | Notes |
|---|---|---|---|
| arm64 (Apple Silicon) | `macos-latest` | WezTerm → kitty → Terminal.app | `.dmg` + `.app` |
| x86_64 (Intel) | `macos-13` | idem | build séparé (pas de cross-compile) |

Détails :

- **Sixel** : Terminal.app n'en a pas → WezTerm recommandé.
- **Signature** : ad-hoc (`codesign -s -`) uniquement ; la notarisation exige
  un compte Apple Developer (99 $/an). Gatekeeper demande « Ouvrir quand même »
  au premier lancement.
- **Universal2** : possible avec `--target-arch universal2` **si** toutes les
  dépendances (curl_cffi…) ont des wheels universelles — ce n'est pas garanti,
  d'où deux builds séparés (arm64 + x86_64).

## 5. Android / Termux

- Pas de sixel standard → **chafa** (blocs) ; la lecture passe par un lecteur
  externe (mpv-android) via `_play_android_external`.
- `--test android` vérifie sur l'appareil : qualité, Match, lanceur, icônes.

## 6. Ce que le paquet garantit sur une machine nue

| Besoin | Fourni par |
|---|---|
| Python + dépendances Python | **embarqués** (PyInstaller) |
| mpv, ffmpeg, yt-dlp | `Requires` du paquet (dnf/apt les installent) |
| aria2, ImageMagick, chafa | proposés au premier lancement (jamais silencieux) |
| Terminal | détecté ; si absent, dialogue avec la commande exacte |
| Icônes | 10 tailles hicolor + `.ico` + `.icns` |
| Menu | `.desktop` avec `Exec=freeflix --app`, `StartupWMClass=freeflix` |
| Fenêtre | `--class=freeflix` (app_id Wayland / WM_CLASS X11) → icône FreeFlix |

## 7. Limites assumées (2.8.0rc1)

1. `.exe` non signé, `.dmg` non notarié (coût des certificats).
2. Pas d'AppImage arm64 pour l'instant (`linuxdeploy` arm64 existe mais la CI
   ne l'installe que sur x86_64).
3. Compatibilité glibc limitée à la distribution du runner pour le binaire Linux.
4. Sur Wayland, l'icône de la barre de titre dépend du couple
   app_id ↔ `.desktop` ; certains thèmes KDE ignorent l'icône fournie par le
   client et utilisent celle de l'application hôte.

## 8. Machine avec AUCUNE dépendance : le parcours exact

FreeFlix ne suppose **rien** installé. Trois niveaux, dans l'ordre :

### Niveau 1 — ce qui est déjà dans le binaire (aucun téléchargement)
Python 3.12, `curl_cffi`, `lxml`, `bs4`, `rich`, `readchar`… tout est gelé
(PyInstaller). Ni python, ni pip, ni uv, ni venv ne sont nécessaires.

### Niveau 2 — binaires auto-installés par FreeFlix (sans sudo, sans dépôt)

`_BINARY_SOURCES` télécharge des exécutables autonomes dans le dossier de
l'utilisateur (`~/.local/share/freeflix-cli/bin`, `%LOCALAPPDATA%` sur Windows) :

| Outil | Linux | macOS | Windows |
|---|---|---|---|
| **yt-dlp** (HLS) | `yt-dlp_linux` / `_aarch64` | `yt-dlp_macos` (universal2) | `yt-dlp.exe` / `yt-dlp_arm64.exe` |
| **ffmpeg** | BtbN (x86_64/arm64) | ffbinaries | BtbN win64/winarm64 |
| **mpv** (lecteur) | ❌ dépôt système | zip officiel (Intel/arm64) | zip officiel (x64/arm64) |
| **aria2c** | ❌ dépôt système | ❌ | zip officiel |

Chaque téléchargement passe un **contrôle d'intégrité** (sha256 quand la
version est figée, plancher de taille sinon) : un fichier tronqué ou une page
d'erreur HTML est rejeté, jamais exécuté.

### Niveau 3 — gestionnaire de paquets (quand il existe)

- **Linux** : `dnf` / `apt` / `pacman` / `zypper` / `apk` pour mpv + aria2 (+
  ImageMagick/chafa), proposé avec la commande exacte.
- **Windows** : `winget` en dernier recours (mpv, aria2, ImageMagick, chafa).
- **macOS** : `brew` si présent, sinon niveau 2 uniquement.

### Terminal : le seul point qui ne peut pas être téléchargé silencieusement

Le terminal doit exister pour afficher quoi que ce soit. Ordre :
WezTerm → Konsole → foot → kitty → xdg-terminal-exec → gnome-terminal →
xfce4 → xterm. Si **aucun** n'existe, FreeFlix **ne peut pas se lancer** : il
affiche un dialogue (`kdialog`/`zenity`/`xmessage`) avec la commande exacte
(`sudo dnf install konsole`), et écrit la raison dans
`~/.cache/freeflix-cli/app-error.log`. C'est le seul cas nécessitant une action
humaine.

### Ce qui reste bloquant sur une machine totalement vide

| Situation | Résultat |
|---|---|
| Pas de terminal graphique du tout | dialogue + commande à installer (obligatoire) |
| Pas d'accès Internet | rien à installer, l'app démarre puis échoue à contenu |
| Windows sans winget ET sans réseau | yt-dlp non installable → lecture impossible |
