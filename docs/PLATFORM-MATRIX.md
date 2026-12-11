# FreeFlix — matrice plateformes / architectures

Document de référence : ce que contient chaque paquet, comment l'application
se lance, et ce qui est vérifié automatiquement avant publication.
Dernière vérification : 2026-12-11 (3.0.0).

## 1. Principe : le terminal est embarqué

FreeFlix est une application **terminal**, mais elle ne dépend plus du terminal
de la machine : chaque paquet embarque **WezTerm**, le terminal qui rend les
pochettes sixel, les icônes Nerd Font et le rendu GPU. La fenêtre que voit
l'utilisateur est WezTerm ; FreeFlix tourne dedans.

- `freeflix --app` ou l'icône du menu lancent WezTerm avec la config FreeFlix.
- Sur un lanceur de bureau, le processus **devient** WezTerm (`exec`) : systemd
  ne tue plus la fenêtre avec le scope transitoire du menu.
- **Migration 2.7 → 3.0** : une installation `uv`/`pip` qui lance `freeflix`
  ouvre WezTerm s'il est présent ; sinon elle affiche un écran bloquant qui ne
  propose que l'installation de l'app (ou quitter). `freeflix --cli` reste
  l'échappatoire serveurs/SSH/Termux.
- Le téléchargement de secours d'un WezTerm managé n'est plus proposé depuis
  l'écran de migration : l'utilisateur installe le paquet natif.

## 2. Linux

| Architecture | Paquets | WezTerm embarqué | Source WezTerm |
|---|---|---|---|
| x86_64 | `.rpm`, `.deb`, `.AppImage` | oui | AppImage officielle Ubuntu 20.04, extraite |
| arm64 | `.rpm`, `.deb` | oui | `.deb` officiel Ubuntu 22.04 arm64 (pas d'AppImage arm64) |

Détails :

- **Taille** : ~82 Mo par paquet (le binaire FreeFlix ~34 Mo + WezTerm ~120 Mo
  décompressé, compressé dans le paquet).
- **Chemins** : `/usr/lib/freeflix/wezterm/` (binaires + libs éventuelles) et
  `/usr/lib/freeflix/wezterm-freeflix.lua`.
- **Menu** : `/usr/share/applications/freeflix.desktop` avec
  `Exec=/usr/lib/freeflix/wezterm/usr/bin/wezterm --config-file=… start
  --always-new-process --class=freeflix -- /usr/bin/freeflix`,
  `Terminal=false`, `StartupWMClass=freeflix`.
- **Pas de fuite** : l'entrée de menu propre à WezTerm n'est pas installée.
- **Wayland pur** (`DISPLAY` absent) : `WINIT_UNIX_BACKEND=wayland` est posé,
  sinon WezTerm meurt avec `XOpenDisplay failed`.
- **glibc** : le binaire gelé est compilé sur **ubuntu-22.04** (glibc 2.35).
- **Vérification du build** : `build-packages.sh` extrait chaque `.rpm`, `.deb`
  et `.AppImage`, puis **exécute le WezTerm embarqué** (`--version`) et valide
  la config et l'entrée de menu. Un paquet sans WezTerm fait échouer le build.

## 3. Windows

| Architecture | Runner CI | Livrable | Terminal |
|---|---|---|---|
| x86_64 | `windows-latest` | **un seul** `freeflix-…-windows-x86_64-setup.exe` | WezTerm x64 |
| arm64 | `windows-11-arm` | **un seul** `freeflix-…-windows-arm64-setup.exe` | WezTerm x64 sous émulation |

Détails :

- L'installateur Inno Setup contient **WezTerm + le moteur FreeFlix + le
  lanceur natif + ImageMagick + chafa**. Il installe dans
  `%LOCALAPPDATA%\FreeFlix`, crée l'icône du menu Démarrer (et du bureau si
  demandé), puis démarre l'application.
- **Pochettes : chafa par défaut** (blocs Unicode, embarqué). WezTerm Windows
  ne rend pas le sixel de façon fiable (issues upstream #5222/#5758) ; le
  sixel/iTerm2 n'est utilisé que si l'utilisateur choisit explicitement
  « sixel ».
- `FreeFlix.exe` est un **lanceur GUI natif** (`/SUBSYSTEM:WINDOWS`, `wWinMain`,
  pas de console). Il démarre `wezterm\wezterm-gui.exe` avec la config et
  `-- "<app>\freeflix-engine.exe"`.
- Le moteur s'appelle **`freeflix-engine.exe`**, pas `freeflix.exe` : sous
  Windows les noms de fichiers sont insensibles à la casse, donc
  `freeflix.exe` et `FreeFlix.exe` sont **le même fichier**. L'ancien paquet
  faisait s'écraser le lanceur par le moteur → une console s'ouvrait. C'est
  corrigé et vérifié.
- Le moteur est la build **console** (il s'attache au pseudo-console de
  WezTerm). La build `--noconsole` onedir n'est qu'une assertion CI : elle n'est
  pas expédiée.
- WezTerm n'a **pas** de build arm64 natif : le binaire x64 tourne sous
  émulation. Il fonctionne, mais ce n'est pas natif.
- **Non signé** : SmartScreen affiche « Windows protected your PC » une fois
  (`More info` → `Run anyway`). Le SHA-256 est publié.
- **Vérification du build** : installation silencieuse réelle dans la CI,
  contrôle de `FreeFlix.exe`, `freeflix-engine.exe`, `wezterm\wezterm-gui.exe`,
  de la config et du raccourci du menu Démarrer ; le lanceur doit être un
  binaire GUI (subsystem 2).

## 4. macOS

| Architecture | Runner CI | Livrable | WezTerm |
|---|---|---|---|
| arm64 (Apple Silicon) | `macos-latest` | `freeflix-…-arm64.dmg` | `WezTerm.app` universel |
| x86_64 (Intel) | `macos-15-intel` | `freeflix-…-x86_64.dmg` | `WezTerm.app` universel |

Détails :

- `FreeFlix.app` contient le moteur (`Contents/MacOS/freeflix`), la config et
  `Contents/Resources/wezterm/WezTerm.app` (bundle complet, dylibs incluses).
- L'exécutable principal du `.app` est `Contents/MacOS/FreeFlix`, un script qui
  `exec` le `wezterm` **dans** le bundle avec la config et le moteur.
- L'archive officielle imbrique `WezTerm.app` dans un dossier : le build le
  trouve récursivement (l'ancien script cherchait à la racine et n'embarquait
  rien).
- `WezTerm.app` est **universel** (x86_64 + arm64) : les deux `.dmg` embarquent
  la même copie native. `lipo` le vérifie.
- Signature **ad-hoc** (`codesign -s -`), pas de notarisation (compte Apple
  payant). Gatekeeper demande « Ouvrir quand même » une fois.
- **Vérification du build** : le script refuse un `.app` sans WezTerm exécutable
  ou sans les deux architectures ; la CI monte le `.dmg` et contrôle le bundle.

## 5. Android / Termux

- Pas de sixel standard → **chafa** (blocs) ; lecture via mpv-android.
- `--test android` vérifie qualité, Match, lanceur et icônes sur l'appareil.

## 6. Ce que le paquet garantit sur une machine nue

| Besoin | Fourni par |
|---|---|
| Python + dépendances Python | **embarqués** (PyInstaller) |
| Terminal (WezTerm) | **embarqué** dans le paquet |
| mpv, ffmpeg, yt-dlp | `Requires`/`Depends` (dnf/apt) ou installateur |
| aria2, ImageMagick, chafa | proposés au premier lancement (jamais silencieux) |
| Icônes | 10 tailles hicolor + `.ico` + `.icns` |
| Menu | `.desktop` (Linux), raccourci Démarrer (Windows), `.app` (macOS) |
| Fenêtre | WezTerm avec `--class=freeflix` (app_id Wayland / WM_CLASS X11) |

## 7. Vérifier soi-même un paquet

```bash
# rpm / deb : WezTerm est-il dedans et s'exécute-t-il ?
rpm -qlp freeflix-*.rpm | grep wezterm/usr/bin/wezterm
dpkg-deb -c freeflix_*.deb | grep wezterm/usr/bin/wezterm
# extraction + exécution
rpm2cpio freeflix-*.rpm | cpio -idm && ./usr/lib/freeflix/wezterm/usr/bin/wezterm --version

# AppImage : AppRun lance le WezTerm embarqué
./freeflix-*.AppImage --appimage-extract
./squashfs-root/AppRun --version

# Windows : l'installateur contient les deux exe + wezterm
freeflix-*-windows-*-setup.exe /VERYSILENT /DIR=C:\Temp\FreeFlixTest
dir C:\Temp\FreeFlixTest\wezterm\wezterm-gui.exe

# macOS : monter le dmg et vérifier le bundle
hdiutil attach freeflix-*.dmg
lipo -info /Volumes/FreeFlix/FreeFlix.app/Contents/Resources/wezterm/WezTerm.app/Contents/MacOS/wezterm
```

## 8. Limites assumées (3.0.0)

1. Exécutables non signés (Windows SmartScreen, macOS Gatekeeper) : certificats
   payants.
2. Pas d'AppImage arm64 (WezTerm ne publie pas d'AppImage arm64 ; le `.deb`
   natif est utilisé).
3. Windows arm64 exécute WezTerm x64 sous émulation (pas de build natif amont).
4. L'AppImage Linux a besoin de FUSE (ou `--appimage-extract-and-run`) pour son
   runtime ; le `.rpm`/`.deb` n'a pas cette contrainte.
5. Sur Wayland, l'icône de la barre de titre dépend du couple
   app_id ↔ `.desktop` ; certains thèmes KDE utilisent l'icône de l'hôte.

## 9. Parcours « machine sans aucune dépendance »

1. **Dans le paquet** : Python, dépendances Python, WezTerm, icônes, menu.
2. **Au premier lancement** : FreeFlix vérifie mpv/ffmpeg/yt-dlp, puis propose
   la commande exacte du gestionnaire de paquets ; aria2/ImageMagick/chafa sont
   optionnels. Rien n'est installé silencieusement.
3. **Si le terminal embarqué manque** (installation source seulement) :
   téléchargement du WezTerm officiel dans le dossier utilisateur, sans root.
4. **Si même cela échoue** : dialogue (`kdialog`/`zenity`/`xmessage`) avec la
   commande d'installation, et raison écrite dans
   `~/.cache/freeflix-cli/app-error.log`.
