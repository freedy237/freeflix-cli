# FreeFlix App — PRD produit (desktop + Android)

> **Version** : 0.1 — 14 décembre 2026
> **Décisions actées** : noyau **Rust** + UI **Flutter** ; **desktop d'abord**, Android ensuite ; **distribution directe** ; gratuit, sans pub, sans abonnement, sans compte obligatoire.
> **Docs liés** : [APP-ARCHITECTURE.md](APP-ARCHITECTURE.md) · [ANALYSE-PLATEFORMES-STREAMING.md](ANALYSE-PLATEFORMES-STREAMING.md) · [ARCHITECTURE.md](ARCHITECTURE.md) (TUI actuelle).

---

## 1. Résumé exécutif

FreeFlix existe aujourd'hui comme un excellent outil terminal : rapide, multi-sources, sans pub, avec téléchargements, sport en direct, AniList et une forte culture « power user ». Le TUI est conservé comme **client officiel à part entière** (utilisateurs avancés, serveurs, SSH, Termux) et comme laboratoire des sources : il n'est ni gelé ni supprimé.

Le produit grand public doit répondre à une autre question : **« je veux regarder un film, une série ou un anime, maintenant, sans rien configurer »**. Cela implique un vrai lecteur intégré, une accueil éditoriale, des profils, une reprise, des téléchargements hors ligne, des notifications et une identité visuelle — mais avec la même promesse : **gratuit, sans pub, sans abonnement, sans compte obligatoire, open source et respectueux de la vie privée**.

Ce document définit le produit. L'architecture technique est dans [APP-ARCHITECTURE.md](APP-ARCHITECTURE.md).

---

## 2. Pourquoi maintenant

- Le marché est verrouillé par les abonnements, les bundles, la publicité et le partage de compte limité ; une partie des utilisateurs, notamment en Afrique et dans les marchés à données coûteuses, reste hors des offres premium.
- FreeFlix possède déjà la matière première : 10 sources, résolution de flux, téléchargements, sous-titres, planning anime, football en direct, AniList, un moteur testé (1 273 tests), et une identité « Cinema Noir ».
- Le TUI exclut une majorité d'utilisateurs non techniques. Le passage à une app desktop/mobile est le levier d'accessibilité le plus important.
- La réécriture Rust + Flutter répond au problème du moteur Python sur Android (`curl_cffi`, extensions natives) et donne une base saine pour le long terme.

---

## 3. Personas

### Awa, 24 ans, Douala, Android milieu de gamme, forfait données limité
- Veut regarder des animes et des films gratuitement, sans compte, sans carte bancaire.
- Utilise son téléphone le soir, télécharge pour regarder hors ligne, économise ses données.
- N'a aucune envie de comprendre « source », « lecteur », « 1080p », « VOSTFR ».
- Attentes : ça marche du premier coup, c'est en français, c'est gratuit, pas de pub, téléchargement simple, mode économie de données.

### Jean, 32 ans, desktop Linux/Windows, grand écran
- Regarde des séries et des films, parfois du sport.
- Veut une app confortable au clavier/souris, des téléchargements de saison, une reprise fiable.
- Accepte un écran « Avancé » pour choisir la source/qualité, mais pas au quotidien.

### Le parent
- Veut des profils, un mode enfant, un PIN, des limites d'âge.
- Ne veut pas que les enfants tombent sur des sources ou des contenus inadaptés.

### L'utilisateur avancé
- Reste sur le TUI (FreeFlix CLI) ou utilise l'onglet « Avancé » : sources, lecteurs, qualité, sous-titres, fichiers.
- Peut tester, signaler, contribuer des sources.

### L'utilisateur anglophone (plus tard)
- Anime VO/sub, films/séries EN ; mêmes principes, sources HiAnime/GoldenMS/YTS en priorité.

---

## 4. Principes produit

1. **Gratuit pour toujours** : pas de pub, pas de palier payant, pas de compte obligatoire, pas de limite artificielle.
2. **Simple par défaut** : un bouton « Regarder ». Les sources, qualités, lecteurs et langues sont choisis automatiquement, avec bascule en cas d'échec.
3. **La technique est invisible** : pas de terminal, pas de clé API, pas de configuration de lecteur, pas de nom de source dans le parcours normal.
4. **Local-first** : les données (profils, historique, listes, téléchargements) restent sur l'appareil. Pas de serveur central, pas de télémétrie par défaut.
5. **Fiable avant riche** : mieux vaut 3 sources qui marchent que 10 qui échouent. Bascule automatique, messages clairs, reprise.
6. **Économe** : données réduites, téléchargements Wi-Fi, images adaptées, low-end Android d'abord.
7. **Ouvert** : GPL, sources en plugins, contributions communautaires, pas de contenu hébergé.
8. **Honnête** : l'app ne promet pas du 4K garanti (cela dépend des sources) ; elle affiche la qualité réelle et propose un repli.
9. **Deux clients, un moteur** : le terminal et l'app cohabitent ; à terme ils partagent le même noyau Rust. Le TUI reste une interface supportée, avec son UX actuelle.

---

## 5. La promesse « gratuit »

- Pas de publicité, pas de sponsor, pas de pré-roll.
- Pas d'abonnement, pas de paywall, pas de compte.
- AniList est **optionnel** et sert uniquement à la synchronisation/reprise ; aucun autre compte n'est requis.
- Pas de télémétrie par défaut ; les rapports de crash sont **opt-in** et anonymisés.
- Mises à jour par GitHub Releases ; dons optionnels.
- Aucun contenu n'est hébergé par FreeFlix : l'app est un client/agrégateur de sources configurables.

---

## 6. Parcours clés

### 6.1 Première ouverture
1. Choix de la langue de l'interface (FR/EN).
2. Choix de la langue des animes (VF / VO).
3. Écran de promesse : « Gratuit. Sans pub. Sans abonnement. Sans compte. » + éventuel « Se connecter à AniList » (passable).
4. Accueil.

**Critère de réussite** : un utilisateur non technique arrive à l'accueil en moins de 60 secondes, sans aide.

### 6.2 Regarder
1. Accueil → héros/rail → fiche.
2. Fiche → « Regarder » (ou « Reprendre »).
3. Le moteur choisit la source, la qualité, la langue et le lecteur ; en cas d'échec, il bascule sur la source suivante.
4. Lecture intégrée ; sous-titres/qualité/audio dans le lecteur ; reprise à la position mémorisée.

**Critère de réussite** : depuis l'accueil, moins de 3 interactions jusqu'à la lecture ; aucune erreur technique visible.

### 6.3 Télécharger
1. Fiche → « Télécharger » → choisir un épisode ou la saison.
2. Choisir la qualité (ou « Automatique » avec estimation de taille).
3. La file s'affiche ; pause/reprise/annulation ; téléchargement Wi-Fi uniquement (mobile).
4. Le contenu apparaît dans « Téléchargements » et se lit hors ligne.

### 6.4 Sport (P1)
1. Accueil → « Sport en direct » → événement.
2. Choix de la qualité (Auto/HD/SD) ; lecture intégrée.
3. Rappels et scores (P1/P2).

### 6.5 Profils
1. Écran de démarrage → choix du profil ; « Gérer les profils » ; PIN si activé.
2. Chaque profil a son historique, sa liste, ses préférences, ses téléchargements visibles.

---

## 7. Navigation et architecture de l'information

### Mobile
- Barre inférieure : **Accueil**, **Recherche**, **Ma liste**, **Téléchargements**, **Profil**.
- Accueil : barre supérieure (logo, recherche, notification), héros, rails.
- Fiche : bouton retour, héros, actions, onglets.
- Lecteur : plein écran, contrôles en surimpression.

### Desktop
- Barre latérale : Accueil, Recherche, Ma liste, Téléchargements, Sport, Profil, Réglages.
- Barre supérieure : recherche globale, profil.
- Accueil : héros large, rails.
- Lecteur : fenêtre/fullscreen ; raccourcis clavier.

### Rails de l'accueil (MVP)
1. Héros (contenu mis en avant, éditorial/manuel ou tendance).
2. **Continuer à regarder**.
3. **Ma liste**.
4. **Nouveautés**.
5. **Planning anime** (si source active).
6. **Top 10 / tendances** (P1).
7. **Parce que tu as regardé…** (P1).
8. **Sport en direct** (P1).
9. **Hubs** (Anime FR, Anime VO, Films, Séries) (P1).

---

## 8. Exigences fonctionnelles

### 8.1 Tableau priorisé

| ID | Fonction | Description | Priorité |
|---|---|---|---|
| PR-01 | Onboarding | Langue UI, langue anime, promesse, AniList optionnel, aucun réglage technique | MVP |
| PR-02 | Accueil en rails | Héros, Continuer, Ma liste, Nouveautés, Planning | MVP |
| PR-03 | Recherche unifiée | Catalogue + sources, dédupliqué, filtres type/genre/année/langue | MVP |
| PR-04 | Fiche média | Affiche/fond, titre, année, genres, note, synopsis, source, actions | MVP |
| PR-05 | Lecteur intégré | HLS/MP4, qualité, audio, sous-titres, reprise, épisode suivant | MVP |
| PR-06 | Choix auto de source | Meilleure source, bascule automatique, message humain | MVP |
| PR-07 | Continuer à regarder | Position exacte, reprise multi-sessions, par profil | MVP |
| PR-08 | Ma liste | Ajout/retrait multi-sources, unifiée | MVP |
| PR-09 | Téléchargements | Épisode/saison, qualité, file, pause/reprise, hors ligne | MVP |
| PR-10 | AniList (optionnel) | OAuth, reprise, progression | P1 |
| PR-11 | Profils | Profils locaux, historique/listes séparés | MVP (alpha) / P1 (PIN, avatars) |
| PR-12 | Réglages | Langue, qualité, sous-titres, téléchargements, données, avancé | MVP |
| PR-13 | Mises à jour | Auto-update desktop ; APK update Android (P1) | MVP desktop |
| PR-14 | Mode avancé | Sources, lecteurs, qualité, journaux de diagnostic | P1 |
| PR-15 | Mode enfant / parental | PIN, limite d'âge, filtres, interface simplifiée | P1 |
| PR-16 | Notifications | Nouveaux épisodes, sport, fin de téléchargement | P1 |
| PR-17 | Sport en direct | Événements, qualité, lecture, rappels | P1 |
| PR-18 | Recommandations / Top 10 | Basées sur l'historique/AniList et listes éditoriales | P1 |
| PR-19 | Hubs | Anime FR, Anime VO, Films, Séries, Sport | P1 |
| PR-20 | Fiche enrichie / X-Ray | Casting, année, durée, notes, qualité du flux, sous-titres | P1 |
| PR-21 | Accessibilité | Contraste, taille de texte, lecteur d'écran, réduction du mouvement | P1 |
| PR-22 | Téléchargements intelligents | Télécharger les N prochains épisodes | P2 |
| PR-23 | PiP / cast / AirPlay | Android/desktop, selon plateforme | P1/P2 |
| PR-24 | Sous-titres avancés | Langue par défaut, style, synchronisation | P1 |
| PR-25 | Trailers | Bande-annonce dans la fiche | P2 |
| PR-26 | Watch party | Visionnage synchronisé | P2 |
| PR-27 | Android TV | Interface 10-foot, télécommande | P2 |
| PR-28 | iOS / PWA | Plus tard, contraintes GPL/App Store | P2/hors MVP |
| PR-29 | Sync cloud | Profils/listes/reprise multi-appareils | P2 |
| PR-30 | Recommandations éditoriales | Collections, choix de la rédaction | P2 |

### 8.2 Critères d'acceptation (MVP)

- **Onboarding** : 3 écrans, échec impossible pour un utilisateur non technique ; aucun secret demandé.
- **Premier lancement** : l'utilisateur voit un contenu prêt à regarder, pas une liste de sources.
- **Lecture** : l'app affiche « Préparation… » puis lit ; en cas d'échec, elle tente une autre source sans jargon et propose « Réessayer ».
- **Reprise** : la position est conservée à ±2 s ; « Reprendre » est visible sur la fiche et le rail.
- **Téléchargement** : un épisode ou une saison se lance en moins de 3 interactions ; la file survit à un redémarrage ; le hors-ligne fonctionne avion activé.
- **Ma liste** : ajouter/retirer un contenu est accessible depuis la fiche, sans connaître la source.
- **Recherche** : un titre se trouve en moins de 3 interactions ; si le catalogue ne connaît pas le titre, la recherche source prend le relais.
- **Gratuit** : aucun écran ne mentionne un abonnement, une pub, un paiement ou un compte obligatoire.
- **Erreur** : jamais de trace technique ; message clair + action (réessayer, changer de source, vérifier le réseau).
- **Performance** : démarrage à froid < 3 s sur un appareil de test milieu de gamme ; première lecture < 8 s quand la source répond.

---

## 9. Sources et couverture

### MVP (desktop, français)
- **Anime-Sama** — anime, films animés, VF/VOSTFR/VO, planning.
- **French-Stream** — séries et films FR.
- **Coflix** — séries et films FR.

### P1
- HiAnime, GoldenMS (anglais), French-Anime, GoldenAnime, Papystreaming.
- Match / YacineTV (sport, P1).
- AniList (sync, P1).
- YTS/EZTV, Nyaa (torrents) : desktop P2, Android plus tard.

### P2
- Les 10 sources actuelles, puis celles qui seront ajoutées.
- Sources légales/publics (ARTE, France.tv, YouTube) comme « hubs » éventuels — à étudier, sans casser la promesse.

**Règle** : une source n'est activée en production que si elle passe un test de lecture réel et un test de non-régression. Les sources fragiles sont masquées par défaut, pas exposées à l'utilisateur.

---

## 10. Écrans et wireframes (indicatifs)

### Onboarding
```
┌──────────────────────────────┐
│         FreeFlix             │
│   Gratuit. Sans pub.         │
│   Sans abonnement.           │
│                              │
│   Langue de l'interface:     │
│   [ Français ] [ English ]   │
│                              │
│              [ Continuer ]   │
└──────────────────────────────┘
```

### Accueil mobile
```
┌──────────────────────────────┐
│ FreeFlix        🔍   🔔      │
│ ┌──────────────────────────┐ │
│ │  HERO : contenu vedette  │ │
│ │  [▶ Regarder] [＋] [ⓘ]   │ │
│ └──────────────────────────┘ │
│ Continuer à regarder         │
│ [▣] [▣] [▣]                 │
│ Ma liste                     │
│ [▣] [▣] [▣]                 │
│ Nouveautés                   │
│ [▣] [▣] [▣]                 │
│ ──────────────────────────── │
│ Accueil Recherche Liste DL   │
└──────────────────────────────┘
```

### Desktop
```
┌────────────┬────────────────────────────────────┐
│ FreeFlix   │ 🔍 Rechercher…                👤  │
│            │ ┌──────────────────────────────┐   │
│ Accueil    │ │  HERO                        │   │
│ Recherche  │ │  [▶ Regarder] [＋] [ⓘ]       │   │
│ Ma liste   │ └──────────────────────────────┘   │
│ Téléch.    │ Continuer à regarder               │
│ Sport      │ [▣] [▣] [▣] [▣]                    │
│ Profil     │ Ma liste                           │
│ Réglages   │ [▣] [▣] [▣] [▣]                    │
└────────────┴────────────────────────────────────┘
```

### Fiche
```
┌──────────────────────────────────────────────┐
│ ←  FOND / AFFICHE                            │
│    TITRE  (2026)  ★ 8.1  ·  Anime  ·  VOSTFR │
│    Genres : Action, Aventure                  │
│    [▶ Reprendre] [＋ Ma liste] [⬇] [ⓘ]       │
│ ──────────────────────────────────────────── │
│ Synopsis…                                    │
│ Saisons : [Saison 1 ▼]                       │
│ Épisodes                                     │
│ 01  Titre de l'épisode       25 min  ✓       │
│ 02  Titre de l'épisode       25 min          │
└──────────────────────────────────────────────┘
```

### Lecteur
```
┌──────────────────────────────────────────────┐
│ ▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣▣ │
│                                              │
│        ▶  00:12 / 24:10                      │
│        ─────────●───────────                 │
│   ↺10   ▶/⏸   ↻10   🔊   CC   ⚙   ⛶        │
└──────────────────────────────────────────────┘
```

### Téléchargements
```
┌──────────────────────────────────────────────┐
│ Téléchargements                              │
│ ──────────────────────────────────────────── │
│ Naruto S1 E01    ████████░░ 78%   ⏸  ✕      │
│ Naruto S1 E02    en attente               │
│ Black Clover S1  terminé     ▶  🗑          │
│                                              │
│ [ Tout mettre en pause ]  [ Wi-Fi uniquement ]│
└──────────────────────────────────────────────┘
```

---

## 11. Design system

### Identité
- **Nom grand public** : FreeFlix (sans « CLI »). Le TUI reste « FreeFlix CLI ».
- **Symbole** : conserver l'idée du lecteur + chevron du logo actuel ; redessiner le wordmark sans « CLI ». Le dégradé cyan → violet reste un signe de marque (logo, chargement), pas la couleur dominante de l'UI.
- **Direction artistique** : **Cinema Noir** — noir chaud, ivoire, ambre, bleu poussière. On assume une identité éditoriale/cinéma, pas un clone de Netflix.
- **Voix** : directe, rassurante, sans jargon ; français d'abord, anglais ensuite.

### Tokens de couleur (base Cinema Noir)
| Rôle | Hex | Usage |
|---|---|---|
| `bg` | `#0B0B0F` | fond général |
| `surface` | `#121216` | cartes, panneaux |
| `surface_alt` | `#1A1A21` | survol, champs |
| `border` | `#3A3A46` | séparateurs |
| `border_soft` | `#2C2C36` | bordures discrètes |
| `text` | `#F4EEE2` | texte principal |
| `muted` | `#8B8792` | texte secondaire |
| `accent` | `#E6B45E` | CTA, focus, marque |
| `accent_soft` | `#6B5630` | remplissage discret |
| `info` | `#7FA8B8` | liens/informations |
| `success` | `#9CCB8A` | téléchargé, vu |
| `error` | `#D96C75` | erreurs |
| `warning` | `#E2C07A` | avertissements |
| `brand_gradient` | `#28C5FF → #B357FF` | logo, héros, chargement (avec parcimonie) |

### Typographie
- **Display / titres** : serif éditoriale (ex. Fraunces) — à bundler sous licence OFL.
- **UI / texte** : sans-serif lisible (ex. Inter).
- **Mono** : informations techniques, badges de source (ex. JetBrains Mono).
- Échelle : 12 / 14 / 16 / 20 / 24 / 32 / 40 px ; titres héros jusqu'à 48 px desktop.
- Interlignage 1.3–1.5 ; pas de tout-majuscules sur les synopsis.

### Composants
HeroBanner, MediaRail, PosterCard (2:3 + progression), ContinueCard (16:9 + barre + « S1 E4 »), Badge (VF/VOSTFR, 4K, Vu, Téléchargé), Chip (filtres), PrimaryButton, IconButton, SegmentedControl, BottomSheet, Dialog, Toast, Skeleton, EmptyState, ErrorState, ProfileAvatar, EpisodeRow, PlayerControls, DownloadRow, SearchBar, SourcePicker (mode avancé).

### Mise en page
- Mobile : marge 16 px ; rail de posters 140×210 ; hero 16:9 ; barre inférieure 64 px.
- Desktop : rail 180×270 ; hero 16:9 ou backdrop ; barre latérale 240 px.
- Grille d'espacement : 4/8/12/16/24/32.
- Rayons : 8 (badges), 12 (cartes), 16 (héros), 999 (pilules).
- Cibles tactiles ≥ 48 dp ; focus clavier visible.

### Mouvement
- 150–250 ms, ease-out ; pas de parallaxe lourde ; **pas d'aperçu vidéo autoplay** par défaut.
- Réduction du mouvement respectée ; chargements en skeleton ; transitions de fiche fluides.
- Images : charger la taille adaptée (poster petit/moyen), cache disque, placeholder flou ; marge de sécurité pour data saver.

### Accessibilité
- Contraste ≥ 4,5:1 sur le texte ; ne pas coder l'information par la couleur seule.
- Textes alternatifs, labels lecteur d'écran, focus, navigation clavier complète.
- Sous-titres/SDH, audio-description quand la source/le flux les expose.
- Taille de texte OS respectée ; boutons assez grands ; réduction du mouvement.
- Traductions FR/EN ; dates/heures localisées.

---

## 11bis. État de la coquille (15/12/2026)

La coquille Flutter existe dans `apps/freeflix_app` : thème Cinema Noir,
navigation latérale desktop / barre basse mobile, accueil, recherche, lecteur,
ma liste, téléchargements et réglages. La recherche est réelle : elle interroge
Anime-Sama, French-Stream et Coflix via le noyau Rust (`flutter_rust_bridge`) et
a renvoyé 23 résultats en live pour « naruto ». Le lecteur `media_kit` joue un
flux HLS de démonstration. Restent à brancher : fiches détaillées, lecture d'un
résultat, ma liste et téléchargements ; Android (NDK, licences) est à préparer.
Le TUI reste le client officiel complet.

## 12. Mobile, réseau et low-end

- **Android 9+** (à valider sur l'appareil le plus bas que l'on veut supporter) ; tester 2 Go de RAM si possible.
- **Mode données réduites** : qualité par défaut 480p/720p, images petites, pas d'autoplay, taille estimée avant téléchargement.
- **Téléchargements Wi-Fi uniquement** par défaut ; alerte en données mobiles ; reprise ; stockage externe/SD si disponible ; gestion de l'espace.
- **Hors ligne** : téléchargements lisibles sans réseau ; profil/historique accessibles.
- **Arrière-plan** : téléchargements via service de premier plan (Android) ; lecture audio/arrière-plan si supportée ; PiP (P1) ; notifications locales (P1).
- **APK** : split par ABI, R8, ressources limitées ; mesurer la taille et la mémoire.
- **Faible connectivité** : timeouts, retry, cache, messages ; mode « économie de données » visible.
- **Compagnon desktop (option P2)** : si une source exige un traitement lourd, le desktop peut servir de relais local ; jamais obligatoire.

---

## 13. Mesures de succès

### Tests utilisateurs (avant beta)
- 5 utilisateurs non techniques (dont 2 sur mobile bas de gamme) :
  - ≥ 80 % arrivent à lancer une lecture sans aide en < 3 minutes.
  - ≥ 80 % comprennent que c'est gratuit, sans pub et sans compte.
  - ≥ 70 % savent reprendre une lecture ou télécharger un épisode.
  - 0 confusion « source / lecteur / qualité » dans le parcours normal.

### Métriques produit (cibles initiales, sans télémétrie centralisée — mesure locale/opt-in)
- Temps jusqu'à la première lecture < 60 s (onboarding compris) ; < 3 interactions depuis l'accueil.
- Taux de lecture réussie ≥ 90 % après bascule automatique.
- Crash-free sessions ≥ 99 %.
- Reprise fiable > 95 % des sessions.
- Téléchargements : taux de réussite ≥ 90 %, reprise > 95 %.
- D1/D7 (opt-in, agrégé) : à définir ; objectif de rétention supérieur au TUI.
- Performance : démarrage < 3 s sur appareil de référence ; mémoire stable.

---

## 14. Hors scope du MVP

- iOS et App Store (contraintes GPL + stores + contenu) ; à réévaluer plus tard.
- TV live généraliste, replay, chaînes.
- Watch party, social, commentaires.
- Jeux, cinéma en salle, achats/locations.
- Publicité, abonnement, paiement, compte FreeFlix.
- Catalogue 100 % légal / partenariats de droits.
- Android TV / TV connected.
- Sources torrents sur mobile.
- Traduction automatique des sous-titres en temps réel (P2).
- Suppression ou gel du TUI : **exclu** — le TUI reste un client officiel.

---

## 15. Feuille de route

| Phase | Contenu | Durée indicative |
|---|---|---|
| **M0 — Cadrage & spikes** | PRD, design system, maquettes cliquables, spike Rust (HTTP/Cloudflare + 1 source), coquille Flutter + lecteur, tests non-geeks | 3–4 semaines |
| **M1 — Desktop alpha** | noyau Rust, catalogue, 3 sources, onboarding, accueil, recherche, fiche, lecteur, continuer, ma liste, téléchargements, réglages, profils simples | 3–4 mois |
| **M2 — Beta desktop** | parental/kids, notifications, Match, AniList, sous-titres avancés, auto-update, installateurs, accessibilité, beta 20 testeurs | 2–3 mois |
| **M3 — Android** | même noyau, UI adaptive, hors ligne, PiP, notifications, mode données réduites, APK, tests low-end | 3–4 mois |
| **M4 — Consolidation** | 6–10 sources, recommandations/Top 10, hubs, X-Ray, PiP/cast, Android TV, iOS/PWA à étudier | continu |

> En solo, multiplier par ~1,5 à 2 et éviter de mener desktop et Android en parallèle. Le TUI reste un **client officiel** pendant toute la transition ; il sera branché sur le noyau Rust via un pont (sans changer son UX).

---

## 16. Risques produit

| Risque | Impact | Mitigation |
|---|---|---|
| Sources instables / disparition | Échec de lecture, confiance | 3 sources solides, bascule auto, health checks, plugins/manifestes, beta |
| Lenteur de la réécriture Rust | Retard | Portage par source, tests de parité, pas de big-bang, garder le TUI |
| Contraintes juridiques / stores | Blocage de distribution, retrait | Distribution directe, plugins/add-ons, pas d'hébergement, avis juridique, marque vérifiée |
| Attentes « Netflix » (4K, catalogue) | Déception | Promesse claire : gratuit, multi-sources, qualité selon source ; afficher la qualité réelle |
| App lourde / low-end | Refus sur les marchés cibles | Tests 2 Go RAM, qualité par défaut basse, images légères, split ABI |
| Confusion « source / qualité » | Abandon | Choix auto, mode avancé caché, messages humains |
| GPL + iOS | iOS impossible en l'état | Android/desktop d'abord ; étudier PWA ou changement de licence plus tard |
| Nom déjà utilisé (FreeFlix HQ, etc.) | Confusion/marque | Vérification de marque avant sortie ; envisager un nom d'app distinct |
| Maintenance des sources | Dérive | Portage structuré, tests live, communauté, hot-patch, télémétrie opt-in sur les erreurs |
| Télémétrie / vie privée | Défiance | Aucune par défaut ; opt-in ; local-first ; politique claire |

---

## 17. Décisions ouvertes

1. Nom public : garder « FreeFlix » (vérification marque à faire) ou trouver un nom d'app distinct ?
2. Langues : FR + EN dès le MVP, ou FR seulement puis EN ?
3. Faut-il inclure les sources anglaises (HiAnime/GoldenMS) dans le MVP ou en P1 ?
4. Profils : dans le MVP ou en P1 ? (recommandé : profils simples en MVP, PIN/enfants en P1.)
5. AniList : P1 ou MVP si le coût d'intégration OAuth est faible ?
6. Android : standalone complet dès le MVP mobile, ou mode « compagnon desktop » en secours ?
7. Politique de télémétrie/crash : totalement absente ou opt-in ?
8. Pont TUI : **PyO3 retenu, implémenté et activé automatiquement si l'extension est installée** ; Anime-Sama, French-Stream et Coflix sont branchés. Reste la publication des wheels et la migration des tests.
9. TUI : conserver l'interface Python actuelle (recommandé) ou la réécrire en Rust (ratatui) plus tard ?
