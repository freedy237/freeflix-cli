# FreeFlix Rust core — spike HTTP/Cloudflare

Ce dossier est le point de départ du **nouveau noyau Rust** de l'app desktop/mobile
(voir [docs/APP-ARCHITECTURE.md](../docs/APP-ARCHITECTURE.md)).

Le crate `freeflix-spike` n'est pas le futur cœur : c'est un banc d'essai qui valide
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
./build.sh run
```

`build.sh` passe automatiquement les en-têtes GCC à bindgen si `clang` n'est pas
installé ; sur une machine avec `clang`/`libclang-dev`, il appelle simplement `cargo`.

## Résultats du 14/12/2026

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

## Prochaines étapes

1. Extraire `freeflix-http` (client, cookies, redirections, cache, retry,
   challenge solver) et `freeflix-sources` depuis ce spike.
2. Porter **Anime-Sama** en premier (fixtures Python + tests de parité), puis
   French-Stream et Coflix.
3. Installer Flutter + `media_kit`, créer la coquille desktop, et brancher
   `freeflix-http` via `flutter_rust_bridge`.
4. Tester `wreq` cross-compilé Android (NDK + `cargo-ndk`).
5. `rustfmt`/`clippy` installés le 14/12/2026 ; ajouter la CI.
6. Définir le pont TUI (EngineClient Python → Rust via PyO3 ou service) : le TUI Python reste un client officiel et ne doit pas être gelé.

## Note licence

Le projet est sous **GPL-3.0-or-later** ; les dépendances Rust doivent être
compatibles (Apache-2.0/MIT pour `wreq`/`wreq-util`, etc.). Vérifier les licences
des crates et de `media_kit`/`libmpv`/`ffmpeg` avant distribution.
