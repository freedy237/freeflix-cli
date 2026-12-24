# FreeFlix CLI Rust core — spike + port Anime-Sama

Ce dossier est le point de départ du **nouveau noyau Rust** de l'app desktop/mobile
(voir [docs/APP-ARCHITECTURE.md](../docs/APP-ARCHITECTURE.md)).

## Crates

| Crate | Rôle |
|---|---|
| `freeflix-core` | types du domaine (`Series`, `Season`, `Episode`, `Player`, `Result`, erreurs) |
| `freeflix-http` | client `wreq` : empreinte navigateur, cookies, redirections, POST JSON |
| `freeflix-sources` | sources ; **Anime-Sama** est portée (recherche, saisons, épisodes, résolveur signé) |
| `freeflix-resolver` | extracteurs de lecteurs : packer, fsvid/vidzy, xtremestream, générique |
| `freeflix-python` | pont PyO3 (`freeflix_engine`) pour le TUI ; actif dès que le wheel est installé |
| `freeflix-spike` | banc d'essai initial (Anime-Sama/French-Stream/Coflix) |

`freeflix-spike` n'est pas le futur cœur : c'est le banc d'essai qui a validé
les choix techniques sur les trois sources du MVP.

## Prérequis

- Rust stable **≥ 1.85** (testé avec 1.100.1, 14/12/2026).
- `cmake`, `gcc`/`g++`, `pkg-config` (BoringSSL, compilation de `wreq`).
- Linux sans en-têtes `clang` complets : `bindgen` (utilisé par `btls-sys`) ne trouve
  pas `stddef.h`. Deux solutions :
  - installer `clang`/`libclang-dev` (paquet système) ; ou
  - passer les en-têtes GCC à bindgen :

    ```bash
    GCC_INC="$(gcc -print-file-name=include)"
    export BINDGEN_EXTRA_CLANG_ARGS="-I$GCC_INC -I/usr/include/x86_64-linux-gnu -I/usr/include"
    ```

  C'est ce qui a permis la compilation sur la machine de travail (où `clang`
  n'était pas installé). À documenter dans la CI / le guide de build.
- Pour Android : NDK + `cargo-ndk` (pas encore testé).

## Lancer

```bash
cd rust
./build.sh test -p freeflix-sources
./build.sh run -p freeflix-sources --example live_anime_sama
```

`build.sh` passe automatiquement les en-têtes GCC à bindgen si `clang` n'est pas
installé ; sur une machine avec `clang`/`libclang-dev`, il appelle simplement `cargo`.

## Pont TUI (14/12/2026)

Le pont est **automatique dès que le wheel `freeflix-engine` est installé** dans
l'environnement Python qui lance `freeflix` :

```bash
# construire la roue (maturin requis : `uv tool install maturin`)
scripts/build-rust-engine.sh
# l'installer dans l'env où tourne le TUI
uv pip install --python ~/.local/share/uv/tools/freeflix-cli/bin/python dist/freeflix_engine-*.whl
```

Pour le développement, `maturin develop` depuis `rust/crates/freeflix-python` suffit.
Sans extension, ou avec `FREEFLIX_RUST_ENGINE=0`, le TUI garde son moteur Python ;
`FREEFLIX_RUST_ENGINE=1` force Rust quand l'extension est disponible. Tout échec
Rust retombe sur Python.

Avec l'extension, Anime-Sama passe par Rust pour `search`, `get_series`, `get_season`
et `resolve_signed_player`. Vérifié en direct : 6 résultats, 5 saisons, VF/VOSTFR,
220 épisodes chacun, m3u8 signé. Tests Python : mapping/dispatch + suite complète
**1283 passés, 7 ignorés**.

L'extra `freeflix-cli[rust]` est déclaré, mais `freeflix-engine` n'est pas encore
publié sur PyPI.

## Résultats du spike (14/12/2026)

Client : `wreq = 6.0.0-rc.31` + `wreq-util = 3.0.0-rc.14`, émulation `Chrome149`,
cookie store activé, redirections activées.

| Source | Test | Résultat |
|---|---|---|
| **Anime-Sama** | Page série `/catalogue/naruto/` | **200**, 5 liens de saisons parsés (Film, Avec Fillers, Kai, Sans Fillers, Films) |
| **Anime-Sama** | API signée (`/api/player/sign` → `/player/...`) | **200**, jeton CSRF + session OK |
| **Anime-Sama** | Lecteur 1 (`/api/player/resolve`) | **422** → fallback iframe suivi → **ansembed.net** → **m3u8 extrait** → **HLS 200** |
| **Anime-Sama** | Lecteur 3 (`/api/player/resolve`) | **200**, `play_url: /player/media?t=…` |
| **French-Stream** | Accueil + recherche AJAX | **200** + **200**, `search-item` présent, pas de challenge `fsschal` ce jour-là |
| **Coflix** | Recherche REST WordPress | **200**, JSON, en-têtes Cloudflare présents, pas de blocage avec Chrome149 |

### Constats importants

1. **Les trois sources répondent avec `wreq`** ; le risque Cloudflare/TLS du portage
   Rust est donc réduit pour le MVP. Le challenge JS `fsschal` n'a pas été déclenché
   pendant ce test, mais le solveur (WebView/cookies) reste dans l'architecture.
2. **`wreq` ne suit pas les redirections par défaut** (contrairement à `reqwest`).
   Il faut `.redirect(wreq::redirect::Policy::default())`, sinon le fallback iframe
   s'arrête sur le 302. C'est indispensable pour le lecteur signé Anime-Sama.
3. **Le cookie store** est nécessaire pour l'API signée (CSRF lié à la session) et
   pour les challenges ; `cookie_store(true)` fonctionne.
4. **`wreq` exige BoringSSL** (`btls-sys`) : la compilation initiale demande CMake et
   les en-têtes GCC pour bindgen sur cette machine. Prévoir la CI et le guide build.
5. **HLS** : le master m3u8 et le `GET` HLS répondent 200 ; `media_kit` pourra lire
   l'URL (ou passer par le proxy local si des en-têtes sont nécessaires).
6. **Aucun Python** n'est nécessaire dans l'app.

## Port Anime-Sama (14/12/2026)

- `./build.sh test -p freeflix-sources` : **11 tests hors ligne**.
- Exemple live : recherche « naruto » → 6 résultats ; série Naruto → 5 saisons ;
  saison 1 → langues **VF + VOSTFR**, 220 épisodes chacune ; lecteur 1 → API
  signée → fallback iframe → m3u8 ; HLS 200.
- La page saison expose les liens `switchVF`/`switchVOSTFR` ; le port Rust les
  découvre (le TUI Python a été backporté avec `_switch_languages` + tests).
- Reste : résolution `lien:` (format 12/11/2026), auto-réparation d'origine,
  planning, catalogue/stockage.

## Résolveur de lecteurs (14/12/2026)

Premier jet de `freeflix-resolver`, qui reprend les extracteurs Python utiles à
French-Stream/Coflix :

- désobfuscation **Dean Edwards** (packer JS) et extraction HLS générique ;
- **fsvid/vidzy** : décodage XOR historique et nouvel algorithme `H + BC`, décoy
  `/troll/` écarté, mêmes en-têtes Referer/Origin/Cookie ;
- **uqload** (dédié, formulaires embed/legacy, HLS signé) ;
- **voe/lulustream** : redirection, config JSON 2026 obfusquée (ROT13 + base64 +
  décalage) et fallback packer/`file:` ;
- **xtremestream**, **vidoza**, **DoodStream** (`pass_md5`, suffixe aléatoire) ;
- hôte `/e/<id>` inconnu : tentative Voe puis extracteur générique.

`./build.sh test -p freeflix-resolver` : **15 tests hors ligne**.
Live sur les lecteurs d'un épisode Coflix : **uqload, xtremestream et voe.sx**
résolus ; vidoza/dood/filemoon répondaient par une erreur/placeholder (le Python
échouait aussi). `filemoon.sx` reste sans extracteur (API 405 côté site).

## Source French-Stream (14/12/2026)

- Recherche AJAX paginée, cartes séries (`data-seasons`), films (`film_api.php`),
  séries/saisons (`ep-data.php`), déballage `fsprotect`, filtre des hôtes morts.
- Live : `FROM` → 4 saisons, saison 1 **VF + VOSTFR** (10 épisodes chacune) ;
  film Naruto → 4 lecteurs ; **uqload** résolu en HLS par `freeflix-resolver`.
- 7 tests French-Stream (23 au total dans `freeflix-sources`) et exemple
  `live_french_stream`.
- Le pont TUI délègue `search_page`/`get_content` au Rust automatiquement ; le
  Python reste le repli. `FREEFLIX_RUST_ENGINE=0` force Python.

## Source Coflix (14/12/2026)

- Recherche HTML + WordPress REST fusionnée, films, séries, saisons par
  panneaux `#panel=K`, épisodes, lecteurs `cfServers`/Lecteurvideo.
- Live : « naruto » → 5 résultats ; film → 13 lecteurs ; xtremestream résolu ;
  Boruto → 1 saison, 90 épisodes, 7 lecteurs par épisode.
- 5 tests Coflix (23 au total dans `freeflix-sources`), exemple `live_coflix`.
- Le pont TUI délègue `search`/`get_content`/`get_season`/`get_episode` au Rust
  automatiquement ; le Python reste le repli (Cloudflare/auto-réparation).

## Prochaines étapes

1. ✅ Port **Anime-Sama** (recherche, saisons, épisodes, résolveur signé).
2. **Sources MVP portées** (Anime-Sama, French-Stream, Coflix) et **résolveur** étendu (uqload, voe, xtremestream, vidoza, Dood, fsvid/vidzy, générique) ; Phase 2 (HiAnime, GoldenMS, Papystreaming…) ensuite.
3. ✅ Coquille Flutter + `media_kit` + `flutter_rust_bridge` (15/12/2026) ;
   `search_all` live sur les trois sources. Prochaine étape : fiches et lecture
   réelle d'un résultat.
4. Tester `wreq` cross-compilé Android (NDK + `cargo-ndk`).
5. Ajouter la CI (`fmt`, `clippy`, tests, `BINDGEN_EXTRA_CLANG_ARGS`).
6. ✅ Pont TUI actif si extension ; wheel construit et extra `freeflix-cli[rust]` déclaré. Reste : publication PyPI/CI multi-plateforme.
7. Le TUI Python reste un client officiel et ne doit pas être gelé.

## Note licence

Le projet est sous **GPL-3.0-or-later** ; les dépendances Rust doivent être
compatibles (Apache-2.0/MIT pour `wreq`/`wreq-util`, etc.). Vérifier les licences
des crates et de `media_kit`/`libmpv`/`ffmpeg` avant distribution.
