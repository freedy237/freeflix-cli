# FreeFlix App — Architecture (Rust + Flutter)

> **Version** : 0.1 — 14 décembre 2026
> **Décisions actées** : noyau **Rust**, UI **Flutter**, **desktop d'abord** (Windows/Linux/macOS), **Android ensuite** ; **distribution directe** ; gratuit, sans pub, sans compte obligatoire.
> **PRD** : [APP-PRODUCT.md](APP-PRODUCT.md) · **Référence TUI actuelle** : [ARCHITECTURE.md](ARCHITECTURE.md).

---

## 1. Objectifs et contraintes

| Objectif | Contrainte / conséquence |
|---|---|
| App grand public non-geek | Lecteur intégré, aucune config source/lecteur/clé API, bascule automatique, messages humains |
| Gratuit, sans pub, sans compte | Local-first ; pas de serveur central ; pas de télémétrie ; dons optionnels |
| Desktop puis Android | Un seul noyau Rust ; UI Flutter adaptative ; desktop d'abord |
| Remplacer le moteur Python | Portage progressif ; le TUI reste un client officiel, à terme branché sur le même noyau Rust |
| Multi-sources robuste | Sources isolées, tests de parité, bascule automatique, manifestes hot-patchés |
| Distribution directe | Installateurs desktop + APK ; pas de store au MVP ; signature des mises à jour |
| Légal / GPL | GPLv3 ; iOS/App Store à part ; pas d'hébergement de contenu ; plugins/add-ons à étudier |
| Bas de gamme / données | Rust + UI légère ; mode données réduites ; téléchargements Wi-Fi ; APK split |

**Hors MVP** : iOS, Android TV, TV live généraliste, torrents mobiles, publicité, paiement, compte FreeFlix, catalogue 100 % licencié.

---

## 2. Vue d'ensemble

```
┌──────────────────────────────┐   ┌──────────────────────────────┐
│ FreeFlix CLI (Python/Rich)   │   │ FreeFlix App (Flutter)       │
│ terminal · serveurs · SSH    │   │ desktop · Android            │
└──────────────▲───────────────┘   └──────────────▲───────────────┘
               │ pont Python (PyO3 / service)      │ flutter_rust_bridge (FFI)
               └────────────────────┬──────────────┘
                                    │
┌───────────────────────────────────▼──────────────────────────┐
│                    freeflix-core (Rust)                      │
│  http/cloudflare · catalog · sources · resolver · downloads  │
│  live/match · subtitles · anilist · storage · config/updates │
└──────────────────────────────────────────────────────────────┘
     │            │             │                │
  SQLite       WebView       CDN/HLS          GitHub Releases
  local        (challenge)   direct           (app + manifests)
```

- **Aucun Python dans l'app** : le noyau est compilé pour chaque plateforme.
- **Le TUI reste un client officiel** : il conserve son UX Python/Rich et son moteur Python tant que les sources ne sont pas portées ; il sera branché sur le même noyau via un pont (PyO3 ou service local, à valider).
- **Flutter** : un seul code UI desktop/Android (+ iOS plus tard), composants natifs, responsive, accessibilité.
- **media_kit** : lecture HLS/MP4, sous-titres, pistes audio, accélération matérielle, PiP/cast via plugins natifs.
- **Pont** : `flutter_rust_bridge` 2.x (types arbitraires, async, flux SSE/codecs, Cargokit/native assets).
- **Local-first** : toutes les données utilisateur dans SQLite sur l'appareil ; les sources/streams sont résolus à la demande.

---

## 3. Organisation du dépôt (monorepo)

Le dépôt reste compatible avec le paquet Python actuel ; on ajoute des espaces de travail sans déplacer le TUI tout de suite.

```
Freeflix/
├── src/freeflix_cli/           # TUI Python (client officiel, UX de référence) — à conserver
├── tests/                      # tests Python existants
├── rust/
│   ├── Cargo.toml              # workspace
│   └── crates/
│       ├── freeflix-core/      # domaine, erreurs, configuration, traits
│       ├── freeflix-http/      # client HTTP/Cloudflare/cookies/cache/proxy
│       ├── freeflix-catalog/   # Cinemeta, AniList, recherche, mapping
│       ├── freeflix-sources/   # une source = un module (traits + impls)
│       ├── freeflix-resolver/  # extracteurs de lecteurs, HLS/DASH, qualité
│       ├── freeflix-downloads/ # files, reprise, HLS/torrents, ffmpeg
│       ├── freeflix-live/      # Match / sport
│       ├── freeflix-subtitles/ # OpenSubtitles/Stremio, formats
│       ├── freeflix-storage/   # SQLite, migrations, repositories
│       ├── freeflix-ffi/       # API flutter_rust_bridge
│       └── freeflix-testkit/   # fixtures, harnais de parité
├── apps/
│   └── freeflix_app/           # projet Flutter (lib, android, linux, windows, macos)
├── data/                       # portails, sélecteurs, manifestes (partagé)
├── docs/
└── tools/                      # scripts de portage/parité, probes live
```

- **Le paquet Python** (`pyproject.toml`, `src/freeflix_cli`) continue de fonctionner pendant la transition ; on y ajoutera un adaptateur `EngineClient` vers le noyau Rust.
- **Le TUI n'est pas déplacé ni supprimé** ; il reste distribué via `uv`/`pip`.
- **Aucun import Python** dans Rust ; la compatibilité se fait par les comportements et les fixtures.
- Un dossier `rust/` et un projet Flutter permettent des builds indépendants ; le TUI n'est pas embarqué dans l'app.

---

## 4. Noyau Rust — modules

### 4.1 `freeflix-core`
- Types du domaine : `Media`, `MediaKind`, `MediaId` (Tmdb/Imdb/Anilist), `SourceId`, `Season`, `Episode`, `Stream`, `StreamVariant`, `Subtitle`, `Profile`, `HistoryEntry`, `WatchlistEntry`, `DownloadTask`, `SourceCapability`, `Language`.
- Traits : `Source`, `CatalogProvider`, `HttpClient`, `ChallengeSolver`, `Storage`, `Downloader`.
- Erreurs typées : `CoreError` (réseau, source, introuvable, challenge, non supporté, stockage, téléchargement, annulé) → mapping vers des messages UI.
- Configuration : préférences, langues, qualité, sources, mode données réduites.
- Logs structurés (`tracing`), logs locaux ; pas de télémétrie.

### 4.2 `freeflix-http`
- Client HTTP asynchrone basé sur **`wreq`** (fork de `reqwest` avec empreintes navigateur JA3/JA4/Akamai, casse des en-têtes, BoringSSL) ou **`rquest`** (à valider en spike ; API susceptible d'évoluer, à épingler).
- Profils d'émulation (`wreq-util`) par hôte ; user-agent ; en-têtes ; cookies ; redirections ; proxy ; DNS.
- Cache HTTP (TTL, clé URL) ; limite de débit par hôte ; retries avec backoff ; timeouts ; circuit breaker.
- Cookies partagés avec les WebView de challenge ; extraction/import des cookies (`cf_clearance`, `fsschal`, etc.).
- **Challenge JS/Turnstile** : interface `ChallengeSolver` ; implémentation WebView par plateforme (ou solveur JS pour cas simples) ; UI affichée seulement si nécessaire ; jamais de FlareSolverr externe pour l'utilisateur final.
- Proxy local (si un CDN exige des en-têtes/cookies) : serveur HTTP localhost en Rust, port aléatoire, injection d'en-têtes, réécriture des manifests/segments, arrêt à la fermeture.
- Journalisation sans secrets (les URLs signées sont masquées, comme dans le TUI actuel).

### 4.3 `freeflix-catalog`
- **Cinemeta/Stremio** pour films/séries (recherche, métadonnées, épisodes, casting, affiches) — pas de clé API.
- **AniList GraphQL** pour les animes (recherche, saisons/épisodes, genres, notes, recommandations, suivi) — OAuth optionnel.
- IDs canoniques et mapping source ↔ catalogue ; déduplication ; confiance de matching ; fallback titre/année.
- Recherche : catalogue d'abord, sources en complément ; résultats unifiés.
- Recommandations : à partir de l'historique local, AniList et listes éditoriales ; pas de profil distant.
- Cache local (SQLite/JSON) avec TTL ; images via CDN/cache disque.
- **Pas de TMDB dans le MVP** (clé API + conditions) ; à étudier plus tard.

### 4.4 `freeflix-sources`
- Trait `Source` :
  ```rust
  #[async_trait]
  pub trait Source: Send + Sync {
      fn id(&self) -> SourceId;
      fn capabilities(&self) -> SourceCapabilities; // movies, series, anime, live, torrent, languages…
      async fn search(&self, ctx: &SourceContext, query: &str) -> Result<Vec<SearchItem>>;
      async fn get_media(&self, ctx: &SourceContext, id: &SourceItemId) -> Result<SourceMedia>;
      async fn get_streams(&self, ctx: &SourceContext, episode: &SourceEpisodeId,
                          preferences: &StreamPreferences) -> Result<Vec<Stream>>;
  }
  ```
- Chaque source : module isolé, tests, fixtures, sélecteurs, portails, langues, priorités.
- Registre : activation par langue, santé, ordre de tentative ; sources masquées si elles échouent.
- Sélecteurs/portails : `data/*.jsonc` + manifestes distants signés/versionnés ; hot-patch sans release, comme aujourd'hui.
- **Plugins** : MVP = sources compilées. P2 = plugins WASM (sandbox) pour la communauté/les add-ons ; jamais de code arbitraire non signé.
- Bascule automatique : essayer la source A, puis B, etc. ; préférences (VF > VOSTFR > VO) ; qualité ; langue ; sous-titres.

### 4.5 `freeflix-resolver`
- Résolution des flux : APIs signées, CSRF, embeds, extracteurs, HLS/DASH, variantes de qualité, sous-titres embarqués.
- Portage de `player.py` : `freeflix-resolver` couvre le packer Dean Edwards, fsvid/vidzy, uqload, voe/lulustream, xtremestream, vidoza, DoodStream et l'extracteur générique. Chaque extracteur = fonction testable + fixtures ; filemoon reste sans extracteur (API 405).
- Analyse de flux : résolution/bitrate/taille estimée ; labels ; cache court.
- Sortie : `Stream { url, headers, kind: Hls|Dash|Mp4|Embed, quality, language, subtitles, source }`.
- Aucun spawn de mpv/VLC dans le noyau ; l'UI joue.
- Si un flux exige des en-têtes : le noyau peut renvoyer l'URL + headers, ou passer par le proxy local.

### 4.6 `freeflix-downloads`
- File persistante, priorité, pause/reprise/annulation, parallélisme, Wi-Fi uniquement, notifications.
- Direct HTTP + HLS (segments, AES-128, remux via ffmpeg si nécessaire) ; DASH plus tard.
- Torrents : `librqbit` (desktop, P2) ; pas de torrents mobiles au MVP.
- Intégration ffmpeg/aria2 : binaires bundlés sur desktop ; Android via Media3/ExoPlayer offline ou équivalent Rust, à valider.
- Stockage : répertoire app (desktop : Downloads/FreeFlix ; Android : app-specific + SD si autorisé), espace, nettoyage, reprise après crash.
- Pas de serveur : tout est local.

### 4.7 `freeflix-live`
- Match/YacineTV : événements, chaînes, flux, qualités, propagation des en-têtes (proxy local), statuts.
- Fuseaux horaires ; cachecourt ; sonde de jouabilité.
- P1 : lecture via media_kit ; rappels/notifications ; scores plus tard.

### 4.8 `freeflix-subtitles`
- APIs Stremio/OpenSubtitles (comme aujourd'hui) ; recherche par IMDb/saison/épisode ; langues.
- Sous-titres intégrés/embarqués ; formats SRT/VTT/ASS ; synchronisation plus tard.
- Aucune clé utilisateur au MVP ; clé OpenSubtitles optionnelle en mode avancé si nécessaire.

### 4.9 `freeflix-storage`
- SQLite (WAL), migrations versionnées, repositories ; chiffrement des secrets via OS keychain (`keyring`/secure storage).
- Profils, réglages, historique, listes, suivis, téléchargements, cache de catalogue, journaux.
- Export/import de sauvegarde (P2) ; pas de sync cloud au MVP.
- Les URLs de flux **expirent** : ne jamais les persister durablement ; stocker la source + l'épisode et re-résoudre à la lecture.

### 4.10 `freeflix-ffi`
- API exposée à Flutter via `flutter_rust_bridge` (Dart généré) : fonctions async, flux de progression, annulation.
- Types publics stables (`MediaSummary`, `Detail`, `Stream`, `DownloadProgress`, `SourceHealth`) ; pas de types internes fuités.
- Gestion d'erreurs : codes + messages localisables ; aucune stack trace brute dans l'UI.

---

## 5. Modèle de données (SQLite)

```sql
profiles(id TEXT PK, name TEXT, avatar TEXT, is_kids INTEGER, pin_hash TEXT,
         created_at INTEGER, updated_at INTEGER)
settings(profile_id TEXT, key TEXT, value TEXT, PRIMARY KEY(profile_id, key))

media(id TEXT PK, kind TEXT, title TEXT, original_title TEXT, year INTEGER,
      synopsis TEXT, poster TEXT, backdrop TEXT, rating REAL,
      genres TEXT, runtime_min INTEGER, status TEXT, updated_at INTEGER)
media_ids(media_id TEXT, provider TEXT, value TEXT,
          PRIMARY KEY(provider, value))
catalog_cache(key TEXT PK, payload TEXT, expires_at INTEGER)

source_items(id TEXT PK, media_id TEXT, source_id TEXT, source_url TEXT,
             title TEXT, language TEXT, confidence REAL, updated_at INTEGER)
source_seasons(item_id TEXT, number INTEGER, title TEXT, source_url TEXT)
source_episodes(item_id TEXT, season INTEGER, episode INTEGER, title TEXT,
                source_url TEXT, air_date TEXT)

history(profile_id TEXT, media_id TEXT, season INTEGER, episode INTEGER,
        position_ms INTEGER, duration_ms INTEGER, source_id TEXT,
        updated_at INTEGER, PRIMARY KEY(profile_id, media_id, season, episode))
watchlist(profile_id TEXT, media_id TEXT, added_at INTEGER,
          PRIMARY KEY(profile_id, media_id))
follows(profile_id TEXT, source_id TEXT, source_item_id TEXT, added_at INTEGER,
        PRIMARY KEY(profile_id, source_id, source_item_id))
downloads(id TEXT PK, profile_id TEXT, media_id TEXT, season INTEGER,
          episode INTEGER, quality TEXT, source_id TEXT, url TEXT, headers TEXT,
          path TEXT, status TEXT, progress REAL, bytes_total INTEGER,
          created_at INTEGER, updated_at INTEGER)
files(id TEXT PK, path TEXT, media_id TEXT, season INTEGER, episode INTEGER,
      size_bytes INTEGER, created_at INTEGER)
```

- Index sur `history(profile_id, updated_at)`, `watchlist(profile_id)`, `downloads(profile_id, status)`.
- `source_episodes` pointe vers la page/API de l'épisode, pas vers un flux signé.
- Les images ne sont pas stockées en base (URL + cache disque).

---

## 6. API FFI (indicative)

```text
init(app_data_dir, platform) -> CoreHandle
profiles_list() / profile_create(name, kids) / profile_select(id)
home(profile_id) -> HomeFeed { hero, continue, my_list, new_releases, planning, sport }
search(profile_id, query, filters) -> SearchResults
media_detail(media_id) -> MediaDetail
media_play_sources(media_id, season, episode, prefs) -> Vec<Stream>
playback_resolve(stream_id) -> Playable { url, headers, proxy_url, subtitles }
history_update(profile_id, media_id, season, episode, position_ms, duration_ms)
watchlist_toggle(profile_id, media_id)
downloads_start(profile_id, media_id, season, episode, quality) /
downloads_pause(id) / downloads_resume(id) / downloads_cancel(id)
downloads_subscribe() -> Stream<DownloadProgress>
sources_list() -> Vec<SourceInfo>
sources_set_enabled(id, enabled)
anilist_login_begin() -> device_code / anilist_poll()
config_refresh() // portails, sélecteurs, santé des sources
```

- Les flux du pont sont utilisés pour la progression des téléchargements, la résolution et les événements de lecture.
- Toute action longue est annulable (`CancellationToken`).

---

## 7. HTTP, Cloudflare et sessions

- **`wreq`/`rquest`** : empreinte TLS/JA4, HTTP/2, casse des en-têtes, cookies ; profils d'émulation par hôte ; à valider en spike (versions, BoringSSL, cross-compilation Android).
- **Cookies** : jar Rust ; import/export depuis la WebView ; persistance par hôte (pas de cookies sensibles en clair dans les logs).
- **Challenges** : `ChallengeSolver` ; WebView (Flutter/native) pour Turnstile/JS ; extraction des cookies et reprise de la requête. Le solveur n'est sollicité que si nécessaire ; interface affichée uniquement quand l'utilisateur doit agir.
- **French-Stream** : le cookie `fsschal` et les miroirs fs26 sont un cas de test dédié ; solution JS à porter ou à résoudre via WebView.
- **Anime-Sama** : CSRF + session + POST signé + fallback iframe ; **porté** avec tests hors ligne.
- **Coflix** : Cloudflare, auto-réparation de domaine, 429 ; à tester.
- **Offline** : cache catalogue + erreurs réseau claires ; pas de lecture sans source.
- **Proxy local** : Rust `hyper`/`axum` sur 127.0.0.1 (port aléatoire), injecte les en-têtes, réécrit les manifests HLS, logs masqués. Utilisé uniquement si nécessaire.

---

## 8. Catalogue et matching

- Recherche catalogue (Cinemeta/AniList) → fiches canoniques ; puis vérification des disponibilités sources.
- Mapping par IDs (IMDb/TMDb/AniList) quand disponible ; sinon titre normalisé + année + épisodes ; score de confiance ; les correspondances douteuses sont proposées mais pas auto-sélectionnées.
- Les sources qui n'ont pas de métadonnées riches (Anime-Sama/French-Stream/Coflix) fournissent au minimum titre/affiche/saison ; le catalogue complète (année, genres, synopsis) si le matching est fiable.
- Langues : `AudioPref` (VF, VOSTFR, VO) + sous-titres ; les capacités des sources guident la bascule.
- Recommandations P1 : AniList (anime), Cinemeta (films/séries), historique local ; listes éditoriales distantes (JSON) sans algorithme centralisé.
- « Continue Watching » : la source de vérité est la table `history`, alimentée par le lecteur ; AniList met à jour en option.

---

## 9. Portage des sources (plan)

### 9.1 Phase 1 (MVP desktop)
1. **Anime-Sama — ✅ porté (MVP)** : recherche, saisons, VF/VOSTFR, épisodes, API signée, fallback iframe ; 11 tests hors ligne + exemple live. Voir §20.
2. **French-Stream — ✅ porté (MVP)** : recherche paginée, films, séries/saisons, langues, épisodes, `fsprotect`, anti-bot/miroirs ; 7 tests + exemple live. Voir ci-dessous.
3. **Coflix — ✅ porté (MVP)** : recherche HTML+REST, films, séries, panneaux de saisons, épisodes, `cfServers`/Lecteurvideo ; 5 tests + exemple live. Cloudflare/auto-réparation restent côté TUI (repli Python).

### 9.2 Phase 2
4. HiAnime, 5. GoldenMS, 6. French-Anime, 7. GoldenAnime, 8. Papystreaming, 9. Match, 10. AniList.

### 9.3 Phase 3
11. YTS/EZTV (torrents desktop), 12. Nyaa (torrents desktop).

### 9.4 Méthode de portage
- Réutiliser les fixtures HTML/JSON des tests Python (`tests/`) et créer un harnais de parité : exécuter Python et Rust sur les mêmes entrées, comparer les JSON normalisés (titres, IDs, saisons, épisodes, qualités, URLs stables). Les différences acceptées sont documentées.
- Tests live non bloquants (nightly) : `probe` sur chaque source, lecture, résolution, avec alerte en cas de dérive.
- Écrire d'abord le **test** d'un comportement, puis le portage ; ne pas copier `player.py` ligne à ligne sans fixtures.
- Un module par source ; sélecteurs/portails dans `data/` ; partage des URLs/constantes.
- Budget indicatif par source : 1 à 3 semaines (plus pour les extracteurs et les challenges JS) ; les sources les plus fragiles (Cloudflare, signatures) en dernier.

### 9.5 TUI et sources pendant la transition
- Le TUI n'est **pas gelé** et ne sera **pas supprimé** : il reste un client officiel (terminal, serveurs, SSH, Termux) et conserve son UX Rich actuelle.
- Pendant que le noyau Rust monte en puissance, les sources non portées restent dans le moteur Python pour que le TUI continue de fonctionner ; les sources déjà portées sont accessibles via le pont.
- Les nouvelles sources et correctifs de sources sont développés d'abord dans le noyau Rust, puis exposés au TUI via le pont ; on évite d'ajouter de nouvelles sources en Python.
- Ne pas casser le TUI : tests UI + tests de parité ; bascule source par source, avec fallback Python tant que la parité n'est pas validée.
- Après parité, le TUI devient un client du noyau Rust ; le code Python de scraping pourra être retiré progressivement, jamais avant validation.
- Alternative à étudier plus tard : un TUI Rust (ratatui) partageant directement le noyau, si le pont Python s'avère trop coûteux.

---

## 10. Lecture et téléchargements

### 10.1 Lecture
- **media_kit** (Flutter) : libmpv sur desktop, ExoPlayer/Media3 ou libmpv sur Android, AVPlayer plus tard.
- Le noyau fournit `Playable { url, headers, proxy_url, subtitles }` ; l'UI joue, affiche les contrôles, suit la position, passe à l'épisode suivant.
- Qualité/audio/sous-titres : media_kit gère les pistes HLS/MP4 ; sous-titres externes via le noyau.
- Reprise : événements de position → SQLite (debounce) ; reprise ±2 s.
- PiP/cast : plugins natifs (Android/desktop), P1/P2 ; fallback « ouvrir dans un lecteur externe » en mode avancé.
- Pas de téléchargement de DRM ; uniquement les flux accessibles aux sources.

### 10.2 Téléchargements
- Desktop : HTTP/HLS Rust + ffmpeg (remux) ; torrents `librqbit` (P2). Android : Media3/ExoPlayer offline pour HLS, ou downloader Rust ; téléchargements en service de premier plan.
- File : sélection d'épisodes/saison, qualité, auto, Wi-Fi uniquement, pause/reprise/annulation, reprise après crash, espace.
- Pas de téléchargement de torrents sur mobile au MVP.
- Estimation de taille et choix de qualité avant lancement ; badge « téléchargé » ; bibliothèque locale.

### 10.3 Live (Match)
- Noyau `freeflix-live` : événements/chaînes/flux ; proxy local si en-têtes requis ; qualité Auto/HD/SD.
- UI : hub Sport (P1) ; media_kit ; rappels/notifications (P1) ; scores plus tard.

---

## 11. Flutter — architecture UI

### 11.1 Paquets (indicatifs)
- `flutter_rust_bridge` (pont Rust), `cargokit`/native assets.
- `media_kit`, `media_kit_video`, `media_kit_libs_video` (lecteur multiplateforme).
- `flutter_riverpod` (état), `go_router` (navigation), `freezed`/`json_serializable` (modèles).
- `flutter_localizations`/`intl` (FR/EN), `flutter_local_notifications`, `workmanager` ou service natif Android, `webview_flutter`/`flutter_inappwebview` (challenges), `cached_network_image`, `path_provider`, `url_launcher`, `share_plus`, `package_info_plus`, `connectivity_plus`, `permission_handler`, `audio_session`, `wakelock_plus`, `screen_brightness`/`volume_controller` (gestes mobiles), `flutter_secure_storage` (si nécessaire).
- Cast/PiP : plugins natifs à choisir après spike ; ne pas promettre au MVP.

### 11.2 Structure
```
lib/
├── main.dart
├── app/ (router, theme, l10n, di)
├── features/
│   ├── onboarding/
│   ├── home/
│   ├── search/
│   ├── detail/
│   ├── player/
│   ├── downloads/
│   ├── watchlist/
│   ├── sports/
│   ├── profile/
│   └── settings/
├── design/ (tokens, composants, typographie)
├── core/ (modèles, repositories, erreurs, bridge)
└── platform/ (Android/desktop : notifications, PiP, cast, services)
```

- **Riverpod** : providers par profil ; les flux Rust alimentent l'état ; cache/erreurs/chargement.
- **Navigation** : `go_router` ; deep links `freeflix://title/...` ; bottom nav mobile / sidebar desktop.
- **État** : pas d'état global mutable ; repositories typés ; annulation des requêtes.
- **Design** : thème custom Cinema Noir (voir PRD) ; composants maison ; mode sombre par défaut ; thèmes P2.
- **Erreurs** : mapper les `CoreError` en messages ; skeletons ; « Réessayer » ; « Changer de source » en mode avancé.
- **Performance** : listes virtualisées, images taille adaptée, cache disque, chargement paresseux des rails, pas d'autoplay preview.
- **Accessibilité** : `Semantics`, focus, contrastes, taille de texte, réduction du mouvement.

### 11.3 Desktop
- Barre latérale, raccourcis clavier, souris, tray/notifications, fenêtre redimensionnable, mini-lecteur (P1), plein écran.
- Linux : AppImage/deb ; Windows : MSIX/NSIS ; macOS : DMG/notarisation (plus tard).
- Mise à jour : manifeste signé + installateur ; rollback.

### 11.4 Android
- UI adaptative, bottom nav, gestes, PiP, notifications, service de téléchargement au premier plan, mode données réduites, économie de batterie.
- APK split ABI ; signature ; mise à jour in-app (PackageInstaller) ou store plus tard.
- Stockage : app-specific + SD ; permissions médias le moins possible.
- Cibles : Android 9+ à valider ; tester 2 Go RAM.


### 11.5 Client terminal (TUI) — client officiel
- **Conservé** : le TUI Python/Rich actuel reste distribué et supporté ; son UX (menus, thèmes, souris, sixel/chafa, clavier, lecteurs mpv/VLC) ne change pas.
- **Pont implémenté et activé automatiquement si l'extension est installée** : crate `freeflix-python` (cdylib PyO3, module `freeflix_engine`) ; wrapper Python `freeflix_cli/rust_engine.py` ; `scraping/anime_sama.py` délègue `search`, `get_series`, `get_season` et `resolve_signed_player` au noyau Rust.
  - Activation : **auto** dès que l'extension est installée (wheel `freeflix-engine`, extra `freeflix-cli[rust]`) ; `FREEFLIX_RUST_ENGINE=0` force Python, `=1` force Rust. Tout échec Rust retombe automatiquement sur Python.
  - **PyO3 retenu** (in-process, pas de port, pas de daemon) ; un service local JSON-RPC reste l'alternative si le packaging de wheels s'avère trop lourd.
  - L'extension est un wheel séparé (`freeflix-engine`), construit via `maturin` ; l'extra `freeflix-cli[rust]` est déjà déclaré mais le paquet n'est pas encore publié sur PyPI. Sur la machine de travail, le wheel a été installé dans l'environnement de l'outil `freeflix`.
- **Migration progressive** : l'adaptateur commence par déléguer au moteur Python existant ; on bascule fonction par fonction/source par source vers Rust dès que la parité est prouvée. Le TUI garde ses lecteurs externes (mpv/VLC) ; seul le pipeline de recherche/résolution/téléchargement est partagé.
- **Tests** : les tests UI Python restent ; ajouter des tests de contrat `EngineClient` et des tests de parité Rust/Python.
- **Jamais de suppression** du TUI sans décision explicite : il fait partie du produit.

---

## 12. Configuration, manifestes et mises à jour

- **Portails/sélecteurs** : JSONC/JSON versionnés dans le dépôt, fetchés via GitHub raw (ou CDN), signés/validés ; fallback embarqué. Même modèle que le TUI actuel.
- **Santé des sources** : fichier de métadonnées (version, priorité, capacités, statut) ; ne contient pas de contenu ; hot-patch.
- **App** : mises à jour via releases GitHub ; manifeste signé (SHA-256) ; rollback si échec ; canal stable/beta.
- **Rust/Flutter** : compilés ensemble ; la logique de sources peut évoluer via manifestes sans publier une nouvelle version, mais un nouveau code source nécessite une release.
- **Plugins WASM (P2)** : sandbox, API stable, signature, catalogue communautaire ; jamais exécutés sans consentement.

---

## 13. Build, packaging et distribution

### 13.1 CI
- GitHub Actions matrix :
  - Rust : fmt, clippy, tests, audit/licences ; builds Linux/Windows/macOS/Android.
  - Flutter : analyze, tests, widget/golden ; builds desktop/Android.
  - Intégration : `flutter test integration_test` sur Linux/Android ; tests de parité Python↔Rust (hors ligne).
- Nightly : tests live des sources, probes de lecture (non bloquants, alertes).
- Artifacts : archives, installateurs, APK split, sommes SHA-256, manifeste de version.

### 13.2 Outils
- Rust cible Android : `cargo-ndk` + NDK ; `cargo` installé localement (spike).
- Flutter : `flutter build linux/windows/macos/apk` ; `media_kit` : bibliothèques natives par plateforme.
- `flutter_rust_bridge` : génération du code Dart, intégration Cargokit.
- Taille : mesurer APK et installeurs ; R8/ProGuard, split ABI, suppression des symboles ; pas de libs inutiles.

### 13.3 Distribution
- **Desktop** : direct (site/GitHub Releases) ; Linux AppImage/deb, Windows MSIX/NSIS, macOS DMG (notarisation plus tard).
- **Android** : APK direct (split par ABI), mise à jour in-app ; Play Store plus tard via build/add-ons.
- **iOS** : hors MVP (GPLv3/App Store + contenu) ; PWA/web ou changement de licence à étudier.
- **Licences** : GPLv3 du projet ; respect des licences tierces (Rust crates, Flutter, libmpv/ffmpeg, polices, icônes) ; fichiers NOTICE ; pas de libs propriétaires.
- **Pas de télémétrie** par défaut ; crash opt-in.

---

## 14. Tests et qualité

- **Tests Rust** : unités par module ; fixtures HTML/JSON ; tests de parsing, résolution, mapping ; harnais de parité avec les tests Python.
- **Tests live** : probes quotidiens des sources (pages, signatures, flux) ; alertes ; pas dans la CI bloquante.
- **Tests Flutter** : widgets, golden, navigation, états d'erreur, accessibilité ; tests d'intégration avec un noyau Rust mocké puis réel.
- **Tests de lecture** : HLS/MP4, sous-titres, pistes audio, reprise, bascule de source, mode avion.
- **Tests Android** : appareils bas de gamme, rotation, arrière-plan, PiP, permissions, stockage, réseau lent.
- **Performance** : démarrage, mémoire, taille APK, temps de première lecture, saturation CPU.
- **Sécurité** : validation des manifestes, signatures, pas d'exécution de JS/plugins non fiables, secrets en keychain, logs masqués, mises à jour signées.
- **Non-régression source** : un changement de site doit être détecté par les probes ; correctifs via manifeste quand possible.

---

## 15. Sécurité, vie privée, légal

- **Vie privée** : pas de compte, pas de télémétrie par défaut, pas de publicité ; données locales ; opt-in uniquement pour crash/diagnostics ; politique claire.
- **Sécurité** : HTTPS ; validation des données distantes ; pas d'exécution de scripts non fiables ; signature des mises à jour/manifestes ; portée minimale des permissions ; WebView isolée.
- **Légal** : FreeFlix n'héberge aucun contenu ; sources configurables ; distribution directe ; add-ons séparés pour un éventuel store ; ne pas monétiser ; consulter un juriste avant lancement public ; prévoir une procédure de retrait (DMCA/takedown).
- **GPLv3** : source disponible ; compatibilité avec les bibliothèques ; iOS/App Store en tension ; ne pas promettre iOS.
- **Marque** : vérifier « FreeFlix » (FreeFlix HQ et autres usages) ; envisager un nom public distinct ; logo/wordmark sans « CLI » pour l'app.

---

## 16. Risques techniques et mitigations

| Risque | Probabilité / impact | Mitigation |
|---|---|---|
| Cloudflare/challenges JS | Élevée / élevée | wreq + WebView ; tests précoces ; repli cookies ; sources prioritaires |
| Extracteurs yt-dlp/player | Élevée / élevée | Portage par source + fixtures ; accepter un sous-ensemble mobile ; garder binaires desktop |
| Téléchargements HLS/Android | Moyenne / élevée | Media3/ExoPlayer offline ; tests ; commencer par direct/HLS simple |
| Torrents mobiles | Moyenne / moyenne | Report P2 ; desktop d'abord |
| Taille APK / bas de gamme | Moyenne / élevée | Split ABI, R8, images, tests 2 Go ; mode données réduites |
| Lenteur du portage Rust | Élevée / élevée | 3 sources MVP, tests de parité, pas de big-bang, TUI conservée |
| Double maintenance TUI/app | Élevée / moyenne | Le TUI reste client officiel ; migration progressive via `EngineClient` ; pas de gel ; correctifs critiques dans les deux ; éviter les nouvelles sources Python |
| Stores/légal | Élevée / élevée | Distribution directe, add-ons, avis juridique, marque |
| PiP/cast/notifications | Moyenne / moyenne | Plugins natifs validés en spike ; hors MVP si bloquant |
| Performance Flutter + libmpv | Moyenne / moyenne | Tests d'appareils, media_kit réglé, éviter surcharges UI |
| Dérive des sources | Élevée / élevée | Probes live, hot-patch, communauté, tests non bloquants |

---

## 17. Jalons techniques

| Jalon | Contenu | Critère de sortie |
|---|---|---|
| **S0 — Spike** | Rust installé ; projet `wreq` ; fetch Anime-Sama + French-Stream + Coflix ; 1 parsing de saisons ; Flutter vide + media_kit | Les 3 sites répondent ou l'on connaît précisément le blocage ; lecture HLS de test |
| **S1 — Noyau** | Types, HTTP, catalog, storage, 1 source, tests | `cargo test` vert ; parité Anime-Sama |
| **S2 — Desktop alpha** | Flutter shell, accueil, recherche, fiche, lecteur, 3 sources, profils simples, téléchargements | 10 testeurs non-geeks ; 1re lecture sans aide |
| **S3 — Beta** | parental, notifications, AniList, Match, sous-titres, auto-update, installeurs | Beta 20 testeurs ; crash-free > 99 % |
| **S4 — Android** | UI adaptative, offline, PiP, notifications, données réduites, APK | Test low-end ; installation/update |
| **S5 — Consolidation** | sources restantes, recommandations, hubs, X-Ray, cast/TV, iOS/PWA | Parité sources ; décision de distribution |

---

## 18. Décisions d'architecture (ADR)

- **ADR-001** : noyau Rust + UI Flutter (retenu).
- **ADR-002** : desktop d'abord, Android ensuite.
- **ADR-003** : distribution directe au MVP ; stores via add-ons plus tard.
- **ADR-004** : catalog first (Cinemeta/AniList), sources en complément.
- **ADR-005** : sources compilées en Rust ; manifestes distants pour portails/sélecteurs ; plugins WASM plus tard.
- **ADR-006** : local-first, pas de serveur central, pas de télémétrie par défaut.
- **ADR-007** : Rust HTTP avec empreinte navigateur (wreq/rquest) + WebView pour challenges.
- **ADR-008** : lecteur media_kit ; pas de mpv externe dans le parcours normal.
- **ADR-009** : TUI conservé comme client officiel ; à terme client du noyau Rust via un pont (PyO3/service) ; aucune suppression.
- **ADR-010** : pas d'iOS au MVP (GPL/App Store/contenu).

---

## 19. Prochaines étapes immédiates

1. **Spike Rust — fait le 14/12/2026** : `rust/crates/freeflix-spike` ; `wreq` ; Anime-Sama/French-Stream/Coflix ; saisons, API signée, fallback iframe, HLS (voir le résultat ci-dessous et [rust/README.md](../rust/README.md)).
2. **Coquille Flutter — ✅ fait le 15/12/2026** : `apps/freeflix_app`, thème Cinema Noir, `flutter_rust_bridge` + Cargokit, `media_kit`, recherche réelle des trois sources et flux HLS de test. Voir le résultat ci-dessous.
3. **Design** : maquettes de l'onboarding, de l'accueil, de la fiche et du lecteur ; test avec 5 non-geeks.
4. **Portage Anime-Sama — fait le 14/12/2026** : première source complète en Rust (recherche, saisons, langues, épisodes, résolveur signé + fallback), 11 tests hors ligne et exemple live. Prochaine source : French-Stream, puis Coflix.
5. **Pont TUI — fait le 14/12/2026** : `freeflix-python`/`freeflix_engine`, wrapper `rust_engine.py`, délégation Anime-Sama, repli Python, tests de mapping. Activation auto dès que l'extension est installée ; wheel construit et installé dans l'outil `freeflix`. Reste : publication PyPI/CI multi-plateforme, migration des tests.
6. **Résolveur — étendu le 14/12/2026** : `freeflix-resolver` (packer, fsvid/vidzy, uqload, voe/lulustream, xtremestream, vidoza, Dood, générique), 15 tests ; uqload, xtremestream et voe résolus en live. Reste : filemoon (mort), Dood/vidoza selon les hôtes, détection Voe inconnue plus fine.
7. **Mettre en place la CI** et le dépôt (branche dédiée, protections), y compris le build maturin/PyO3.
8. **Empaqueter l'extension** `freeflix-engine` avec `freeflix-cli` (wheels par plateforme) et activer le pont par défaut après parité.

### Résultat du spike S0 (14/12/2026)

- **Client** : `wreq 6.0.0-rc.31` + `wreq-util 3.0.0-rc.14`, émulation `Chrome149`, cookie store, redirections activées.
- **Anime-Sama** : page série **200**, 5 liens de saisons parsés ; API signée **200** ; lecteur 1 → `resolve` **422** → fallback iframe suivi → **ansembed.net** → **m3u8** → HLS **200** ; lecteur 3 → `play_url: /player/media`.
- **French-Stream** : accueil **200**, recherche AJAX **200**, `search-item` présent, pas de challenge `fsschal` déclenché ce jour-là.
- **Coflix** : recherche REST **200** (JSON) avec en-têtes Cloudflare, pas de blocage avec Chrome149.
- **Constats** :
  - `wreq` **ne suit pas les redirections par défaut** : activer `redirect::Policy::default()`, sinon le fallback Anime-Sama s'arrête au 302.
  - Le **cookie store** est indispensable pour l'API signée (CSRF lié à la session).
  - La compilation de `wreq`/`btls-sys` exige CMake + BoringSSL ; sans `clang`, bindgen a besoin des en-têtes GCC via `BINDGEN_EXTRA_CLANG_ARGS` (voir `rust/README.md`).
  - Le risque TLS/Cloudflare du portage Rust est **réduit** pour ces trois sources. Restent : challenge JS, cross-compilation Android, extracteurs yt-dlp/player, et la coquille Flutter.
- **Depuis (15/12/2026)** : coquille Flutter, `media_kit` et première frame Wayland validés ; Android NDK/`cargo-ndk` et lecture réelle d'un résultat restent à faire.

### Résultat du port Anime-Sama (S1, 14/12/2026)

- **Crates** : `freeflix-core` (types), `freeflix-http` (`wreq` + cookies + redirections), `freeflix-sources` (Anime-Sama), `freeflix-spike` (banc d'essai).
- **Couvert** : recherche (6 résultats pour « naruto »), série (5 saisons), saisons **VF + VOSTFR** (220 épisodes chacune), résolution signée (lecteur 3 → `play_url`, lecteur 1 → 422 → fallback iframe → m3u8), HLS 200.
- **Tests** : 11 tests hors ligne (`./build.sh test -p freeflix-sources`), `clippy` propre ; exemple live `./build.sh run -p freeflix-sources --example live_anime_sama`.
- **Amélioration** : la page saison expose les liens `switchVF`/`switchVOSTFR` ; le port Rust les découvre. Ce comportement a été **backporté au TUI Python** (`_switch_languages` + tests) pour que le terminal propose aussi VF.
- **Reste** : résolution `lien:` (format 12/11/2026) à porter, auto-réparation d'origine, catalogue, stockage, pont TUI ; Flutter non installé.

### Résultat du port French-Stream (S1, 14/12/2026)

- **Couvert** : recherche AJAX paginée (25 résultats pour « from » + `has_more`), cartes séries (`data-seasons`), films via `film_api.php`, séries via `ep-data.php` (épisodes triés numériquement), `fsprotect` déballé, hôtes morts filtrés.
- **Live** : `FROM — 4 saisons` ; saison 1 **VF + VOSTFR**, 10 épisodes chacune ; film Naruto, 4 lecteurs ; **uqload** résolu en HLS par `freeflix-resolver`.
- **Tests** : 7 tests French-Stream (18 au total dans `freeflix-sources`), exemple `live_french_stream`.
- **Pont TUI** : `french_stream.search_page` et `get_content` passent par Rust dès que l'extension est installée, avec repli Python.
- **Reste** : Coflix ; extracteurs voe/lulustream, uqload dédié, filemoon ; challenge JS complet (WebView) et auto-réparation d'origine.

### Résultat du port Coflix (S1, 14/12/2026)

- **Couvert** : recherche HTML + WordPress REST fusionnée, films (`/film/`), séries (`/anime/`, `/serie/`), saisons par panneaux `#panel=K`, épisodes et lecteurs `cfServers`/Lecteurvideo.
- **Live** : recherche « naruto » → 5 résultats ; film → 13 lecteurs ; **xtremestream** résolu ; Boruto → 1 saison, 90 épisodes extraits, 7 lecteurs par épisode.
- **Tests** : 5 tests Coflix (23 au total dans `freeflix-sources`), exemple `live_coflix`.
- **Pont TUI** : `coflix.search`, `get_content`, `get_season`, `get_episode` passent par Rust quand l'extension est installée, avec repli Python (Cloudflare/auto-réparation conservés).
- **Reste** : Phase 2 des sources ; finitions de l'app (fiches, lecture d'un résultat, ma liste, téléchargements, Android) ; finitions du résolveur (filemoon mort, Dood/vidoza selon hôtes, sources Cloudflare).

### Résultat de la coquille Flutter (15/12/2026)

- **Environnement** : Flutter 3.50.3 / Dart 3.14.3 dans `~/opt/flutter` ; clang 21, Ninja 1.13 et libmpv 0.41 installés en espace utilisateur ; JDK 17 présent ; `scripts/flutter-env.sh` centralise PATH, pkg-config et `LD_LIBRARY_PATH`.
- **Projet** : `apps/freeflix_app` (Linux + Android), thème Cinema Noir, navigation latérale desktop / barre basse mobile, accueil, recherche, lecteur, ma liste, téléchargements et réglages.
- **Pont** : `flutter_rust_bridge` 2.13 + Cargokit. `search_all` interroge Anime-Sama, French-Stream et Coflix en parallèle ; **23 résultats live** pour « naruto ». Le bootstrap charge `bundle/lib/librust_lib_freeflix_app.so` (le chargeur FRB par défaut vise `rust/target/release`).
- **Lecteur** : `media_kit` + libmpv, flux HLS de démonstration.
- **Validé** : `flutter analyze` propre, `flutter test` (1 test), `flutter build linux --debug` et release ; première frame en Wayland natif avec le rendu par défaut (Impeller) ; le Xwayland du banc de test ne produit pas de première frame, même pour une application Flutter minimale.
- **Packaging (15/12/2026)** : `.deb` Linux avec icône/entrée de menu et dépendances calculées (`libmpv2` inclus), APK Android universel signé debug. NDK 28.2 + cibles Rust Android installés. Workflow `.github/workflows/app-installers.yml` pour Linux/Android/Windows/macOS, avec release sur tag `app-v*`.
- **Reste** : fiches détaillées et lecture d'un résultat, ma liste/téléchargements, signature Android release, builds natifs Windows/macOS via CI (non exécutés ici), AppImage/RPM.
- **Conservé** : le TUI Python/Rich reste le client officiel et complet.

### Résultat du pont TUI (auto si extension, 14/12/2026)

- Crate `freeflix-python` (PyO3/abi3, module `freeflix_engine`) + wrapper `freeflix_cli/rust_engine.py`.
- `anime_sama.py`, `french_stream.py` et `coflix.py` délèguent recherche, séries, saisons, contenu, épisodes et résolveur signé Anime-Sama au Rust dès que l'extension est installée ; `FREEFLIX_RUST_ENGINE=0` force Python. Repli automatique sur toute erreur. La résolution des lecteurs du TUI reste Python ; le résolveur Rust est destiné à l'app.
- Vérifié en direct : Anime-Sama (5 saisons, VF/VOSTFR, 220 épisodes, m3u8 signé), French-Stream (25 résultats, FROM 4 saisons, film Naruto) et Coflix (5 résultats, Boruto 90 épisodes, film 13 lecteurs).
- Suite Python : **1291 passés, 7 ignorés** ; 23 tests sources + 15 tests résolveur ; tests de mapping/dispatch ajoutés.
- Packaging : wheel `freeflix-engine` (abi3, manylinux x86_64 construite localement), extra `freeflix-cli[rust]` ; publication PyPI/CI multi-plateforme encore à faire. L'extension est installée dans l'environnement du `freeflix` local : le TUI y utilise Rust automatiquement.

### Outils à installer
- Rust (cargo/rustup) — installé sur la machine de travail (v1.100.1 au 14/12/2026) ; `rustfmt`/`clippy` installés.
- Flutter 3.50.3 + Dart 3.14.3 installés dans `~/opt/flutter` ; `scripts/flutter-env.sh`.
- Android SDK présent (`~/Android/Sdk`, plateforme 36, build-tools 36) et JDK 17 installé ; **NDK, `cargo-ndk` et acceptation des licences restent à faire**.
- Desktop Linux : clang 21, Ninja 1.13, en-têtes GTK et libmpv 0.41 installés en espace utilisateur ; `media_kit` et `flutter_rust_bridge_codegen` 2.13 disponibles.
- Pont TUI : `maturin` + headers Python ; `cargo test --workspace` inclut le crate PyO3.
- Pont TUI : `maturin` (installé via `uv tool` sur la machine) + Python headers ; `cargo test --workspace` inclut le crate PyO3.
- CI : prévoir `BINDGEN_EXTRA_CLANG_ARGS` (ou `clang`/`libclang-dev`) pour BoringSSL.

### Références
- [wreq — HTTP client à empreinte navigateur](https://github.com/0x676e67/wreq) · [rquest](https://crates.io/crates/rquest)
- [flutter_rust_bridge](https://github.com/fzyzcjy/flutter_rust_bridge) · [Cargokit](https://github.com/irondash/cargokit)
- [media_kit](https://github.com/media-kit/media-kit) · [Flutter](https://docs.flutter.dev)
- [Cinemeta/Stremio](https://v3-cinemeta.strem.io) · [AniList API](https://anilist.gitbook.io/anilist-apiv2-docs/)
- [serious_python](https://github.com/flet-dev/serious-python) (option écartée après décision Rust/Flutter)
