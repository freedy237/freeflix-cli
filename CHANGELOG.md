# Changelog

## 2.8.0rc1 — release candidate (unique)

**FreeFlix devient une application : son terminal est WezTerm, embarqué.**

- `freeflix --app` ouvre FreeFlix dans **sa** fenêtre WezTerm (sixel, Nerd Fonts
  inclus, GPU), sans passer par le terminal de l'OS. Le processus **devient** le
  terminal (`exec`) : un lanceur de bureau ne tue plus la fenêtre.
- **WezTerm est embarqué** dans chaque paquet — `.rpm`/`.deb`/`.AppImage`
  (`/usr/lib/freeflix/wezterm`), Windows (`FreeFlix.exe` + `wezterm/`), macOS
  (`WezTerm.app` dans `Contents/Resources`). S'il manque → téléchargé au premier
  lancement. Aucun autre terminal n'est utilisé.
- **Windows** : **un seul `.exe`** (installateur Inno Setup) contenant WezTerm,
  le moteur et un lanceur natif `FreeFlix.exe` (`/SUBSYSTEM:WINDOWS`,
  `wWinMain`, zéro console). Installation dans `%LOCALAPPDATA%\FreeFlix`, icône
  du menu Démarrer, démarrage de l'app. Le moteur s'appelle
  **`freeflix-engine.exe`** : `freeflix.exe` et `FreeFlix.exe` sont le même
  fichier sous Windows (casse ignorée), et l'ancien nom faisait écraser le
  lanceur par le moteur — d'où la console qui s'ouvrait.
- **Linux** : `.rpm`/`.deb` **et `.AppImage`** embarquent WezTerm
  (`/usr/lib/freeflix/wezterm`) ; arm64 utilise le `.deb` WezTerm natif (pas
  d'AppImage arm64). Téléchargement vérifié par SHA-256 ; le build extrait
  chaque paquet et **exécute** le WezTerm embarqué, et échoue si WezTerm manque.
  Binaires compilés sur **glibc 2.35** (ubuntu-22.04), `.desktop` en chemin
  absolu.
- **macOS** : `.dmg` avec `WezTerm.app` **universel** (x86_64 + arm64) dans le
  `.app`, signature ad-hoc. L'archive imbrique `WezTerm.app` : le build le
  trouve récursivement et refuse un `.app` sans WezTerm exécutable.
- **Machine nue** : Python embarqué, `yt-dlp` auto-téléchargé (binaire autonome
  par OS/arch), mpv/ffmpeg/yt-dlp déclarés en dépendances des paquets, terminal
  fourni. Dialogue + commande exacte si rien ne peut être installé.
- **Plus de PyPI pour les RC** : un RC est un build de test ; les versions
  stables seules vont sur PyPI.


### Vérifications de packaging (2.8.0rc1)

- **Linux** : `build-packages.sh` extrait le `.rpm`, le `.deb` et l'`.AppImage`
  produits, lance `wezterm --version`, valide la config et l'entrée de menu ;
  un paquet sans WezTerm fait échouer le build. Le `.rpm`/`.deb` arm64 est
  contrôlé `AArch64` via `readelf`.
- **Windows** : la CI compile le lanceur avec MSVC, puis **installe réellement**
  le setup en silencieux, vérifie `FreeFlix.exe`, `freeflix-engine.exe`,
  `wezterm\wezterm-gui.exe`, la config, le raccourci du menu Démarrer et le
  subsystem GUI (2). Le lanceur a aussi été validé sous Wine (argv exact).
- **macOS** : la CI monte le `.dmg` et vérifie le bundle, `lipo` (x86_64 +
  arm64), la config et la signature ad-hoc.
- **AppImage** : `AppRun` lance le WezTerm embarqué (plus le binaire nu), avec
  une entrée `.desktop` relative (`Exec=AppRun`).
