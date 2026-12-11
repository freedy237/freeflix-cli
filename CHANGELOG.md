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
- **Windows** : `FreeFlix.exe` est une build **`--onedir` sans console** (plus de
  terminal Windows au double-clic, plus de plantage `%TEMP%\_MEI…`), et l'icône
  FreeFlix est écrite dans `wezterm.exe` (ressources de l'exe).
- **Linux** : binaires compilés sur **glibc 2.35** (ubuntu-22.04) → vérifiés sur
  Ubuntu 22.04/24.04/26.04 et Debian 12. `.desktop` en chemin **absolu**, donc
  une ancienne install `uv`/`pip` ne peut plus masquer l'app (elle est signalée
  avec la commande de désinstallation).
- **macOS** : `.dmg` avec `WezTerm.app` dans le `.app`, signature ad-hoc.
- **Machine nue** : Python embarqué, `yt-dlp` auto-téléchargé (binaire autonome
  par OS/arch), mpv/ffmpeg/yt-dlp déclarés en dépendances des paquets, terminal
  fourni. Dialogue + commande exacte si rien ne peut être installé.
- **Plus de PyPI pour les RC** : un RC est un build de test ; les versions
  stables seules vont sur PyPI.

