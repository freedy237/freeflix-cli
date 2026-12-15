# FreeFlix App (Flutter + Rust)

Première coquille de l'application de bureau FreeFlix. Le client terminal
(`freeflix`) reste distribué et supporté séparément.

## État actuel

- **Interface** : thème Cinema Noir, coquille responsive (barre latérale desktop
  / navigation basse mobile), accueil, recherche, lecteur, ma liste,
  téléchargements, réglages.
- **Recherche réelle** : `search_all` interroge Anime-Sama, French-Stream et
  Coflix en parallèle via `flutter_rust_bridge` et le noyau Rust. Vérifié en
  live : 23 résultats pour « naruto ».
- **Lecteur** : `media_kit` + libmpv, flux HLS de démonstration depuis l'accueil
  (Big Buck Bunny).
- **Pont Rust** : crate `rust/` générée par FRB, Cargokit, chargement de la
  bibliothèque depuis `bundle/lib/` sur Linux. L'API publique est
  `rust/src/api/search.rs`.
- **Installateurs** : `.deb` Linux (menu des applications, aucune commande),
  APK Android universel (arm64 + armv7 + x86_64) et recettes CI pour Windows
  (installateur Inno Setup) et macOS (DMG).
- **Pas encore branché** : fiches détaillées, lecture d'un résultat de recherche,
  saisons/épisodes, ma liste, téléchargements. Les pages correspondantes
  affichent un état vide explicite.

## Installer / lancer

- **Linux (Ubuntu/Debian)** : double-cliquer sur
  `dist/app-linux/freeflix-app_0.1.0-1_amd64.deb`. Le paquet installe FreeFlix
  dans le menu des applications et tire ses dépendances (dont `libmpv2`).
- **Android** : copier `dist/app-android/freeflix-app-android-universal-debug-signed.apk`
  sur le téléphone, autoriser les sources inconnues, l'installer. C'est une
  préversion signée avec la clé de debug Android.
- **Windows / macOS** : les installateurs sont produits par le workflow
  `.github/workflows/app-installers.yml` sur des runners natifs (impossible de
  les compiler sur Linux). Un tag `app-v*` attache les artefacts à une release.

Pour développer, depuis la racine du dépôt, **dans la session GNOME/Wayland** :

```bash
source scripts/flutter-env.sh
scripts/run-freeflix-app.sh
```

Le script source l'environnement de développement (Flutter, JDK 17, clang/ninja
utilisateur, libmpv) puis lance `flutter run -d linux`.

Build seul :

```bash
source scripts/flutter-env.sh
cd apps/freeflix_app
flutter build linux --release
```

Le bundle de debug produit par `flutter build linux --debug` se trouve dans
`build/linux/x64/debug/bundle/`. En développement, `libmpv.so.2` est cherché
via `LD_LIBRARY_PATH` (positionné par `scripts/flutter-env.sh`) ; le `.deb`
déclare `libmpv2` en dépendance système.

## Développement du pont

Après modification de `rust/src/api/*.rs` :

```bash
source scripts/flutter-env.sh
cd apps/freeflix_app
flutter_rust_bridge_codegen generate
```

Le crate FFI dépend des crates du workspace racine (`freeflix-http`,
`freeflix-sources`) par chemins relatifs. `flutter_rust_bridge_codegen` 2.13.0
est installé dans `~/.local/bin` sur la machine de développement.

## Affichage / rendu

Le rendu par défaut de Flutter (Impeller) est conservé. La première frame a été
validée en **Wayland natif**. Le serveur Xwayland de la machine de test ne
produit pas de première frame, y compris pour une application Flutter minimale :
lancer l'app depuis la session GNOME/Wayland (`WAYLAND_DISPLAY` hérité).

## Polices

- **Fraunces** (titres) et **Inter** (interface), licences OFL incluses dans
  `assets/fonts/` (Google Fonts).
- Mark de marque maison sans le suffixe « CLI ».
