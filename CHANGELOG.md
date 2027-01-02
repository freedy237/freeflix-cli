# Changelog

## 3.6.0 — scores en direct et lecture sans coupure

### FreeFlix CLI App

- **Scores en direct** : dans Sport, sur la carte d’accueil et sur la page d’un match, les matchs en cours affichent leur score. ESPN fournit le football, la NBA, la NFL, la NHL et le sport universitaire ; YSScores prend le relais pour les championnats qu’il ne couvre pas. Seuls les matchs en direct montrent un score, mis à jour toutes les 30 secondes.
- **beIN Qatar** : les qualités de beIN MENA et de YacineTV sont regroupées sous « Recommandé » et « Autre source ». beIN MENA est recommandée dès qu’elle répond ; YacineTV prend sa place si elle ne répond pas.
- **Qualité adaptative** : les films et les séries suivent le débit réel de la connexion sans couper la lecture. La vitesse mesurée est retenue pour choisir la qualité de départ, et les chaînes en direct gardent un garde-fou plus prudent.
- **Lecture plus solide** : les morceaux suivants sont téléchargés à l’avance sur plusieurs connexions, le début du film et de l’épisode suivant est préparé, les liens expirés sont remplacés en cours de lecture et la position du spectateur est conservée après une coupure.
- **Connexion perdue** : la vidéo attend le retour du réseau et reprend seule au bon endroit, sans sauter de passage. Les téléchargements laissent la priorité à la vidéo en cours.
- **Téléchargements** : reprise plus fiable sur mauvais réseau, HLS segment par segment, fichiers en plusieurs morceaux, déchiffrement intégré et liens renouvelés automatiquement, y compris sans yt-dlp sur Android.
- **Android TV** : la mise à jour depuis l’application est adaptée aux téléviseurs sans navigateur (mise à jour automatique, accès aux « sources inconnues », installateur de secours, notification pour rouvrir l’application) ; le son est réglé pour garder l’image et le son synchronisés.
- **Chaînes et sport** : le catalogue des chaînes reste en mémoire pendant la session et les matchs se préchargent quand on bascule entre Sport et Chaînes.
- **Divers** : cache vidéo nettoyé au démarrage sur mobile, détection de la connexion pour attendre qu’elle revienne, et nouveaux textes traduits.

### FreeFlix CLI

- **Reprise** : une coupure de connexion n’est plus prise pour la fin du film ; le terminal ne passe plus à l’épisode suivant quand la lecture s’arrête avant la fin.

## 3.5.3 — chaînes camerounaises dans FreeFlix Live

### FreeFlix CLI App

- **Cameroun** : la playlist PremiumTV Cameroun est fusionnée au catalogue Live TV en plus d’iptv-org, avec cache local en cas de coupure réseau, pour rafraîchir les flux de CRTV, Balafon TV, CAM 10 TV, For You TV, Dream Channel, PLEX TV et Play TV.
- **CRTV officiel** : CRTV, CRTV News et CRTV Sports and Entertainment reçoivent leur source officielle MyCRTV avec lien signé renouvelé à la demande, en complément des anciennes sources.
- **Qualités et secours** : les flux camerounais sont testés comme les autres chaînes ; seules les qualités qui répondent réellement sont proposées.

## 3.5.2 — lecture TV Android plus fluide

### FreeFlix CLI App

- **Android TV** : la vidéo dispose de sa propre surface et le chip vidéo l’envoie directement à l’écran ; moins d’images perdues et une lecture plus fluide sur les téléviseurs.
- **Fréquence d’écran** : le téléviseur peut passer sur la fréquence exacte du film (24 i/s) avec retour automatique à la normale.
- **Robustesse** : si la sortie vidéo refuse le format ou si les images arrivent trop en retard, le lecteur bascule sur un autre rendu ou relance la lecture, en restaurant la piste audio et les sous-titres choisis.

### FreeFlix CLI

- **Démarrage** : le terminal s’ouvre correctement sur Python 3.9.
- **Cache Windows** : les fichiers temporaires du cache ne restent plus derrière eux.

## 3.5.1 — publication 3.5 rétablie

### FreeFlix CLI

- **Torrents** : la détection d’un fichier vidéo juste créé tient compte des horodatages arrondis à la seconde par certains systèmes de fichiers ; le test de lecture pendant téléchargement ne dépend plus de cette granularité.

## 3.5.0 — interface FreeFlix 3.5 et directs mobiles fiables

### FreeFlix CLI App

- **Interface 3.5** : posters avec menu au clic droit ou à l’appui long, transition du poster vers sa fiche, marqueur de téléchargement, horloge localisée, chargements animés, panneau Apparence (couleurs et tailles des posters) et pages locales pour retrouver les vidéos téléchargées.
- **Bibliothèque et lecture** : suivi des titres et de l’historique harmonisé, reprise locale des téléchargements, meilleure réactivité tactile, télécommande et affichage Cast.
- **Téléchargements et recherche** : états de téléchargement plus fiables, reprise et lecture locale, recherche et fiches enrichies.
- **Direct sur téléphone** : les playlists complètes FreeFlix gardent tout leur tampon de segments au lieu d’être réduites à trois ; les lecteurs mobiles ne redémarrent plus en boucle sur quelques secondes.
- **Proxy du direct** : seuls les vieux segments de tête réellement refusés sont retirés ; un segment manquant n’est plus remplacé par un autre moment de la chaîne, ce qui provoquait des répétitions à l’écran.
- **YacineTV et beIN Qatar** : les qualités ne sont annoncées que si le flux contient réellement une piste vidéo ; les sources vérifiées prennent le relais quand YacineTV ne fournit que l’audio.

### FreeFlix CLI

- **Terminal** : images et sixel plus fiables, animations mesurées, sélecteur de prévisualisation et affichage des langues améliorés.
- **Sources et lecture** : gestion des pannes et des formats renforcée sur les handlers, sous-titres, French-Stream, anime et YTS ; lecteur plus stable et reprise plus propre.
- **Suivi et notifications** : AniList, progression, historique, reprise et notifications mieux synchronisés.

## 3.4.6 — lecture YacineTV réparée et secours vidéo fiable

### FreeFlix CLI App

- **YacineTV** : une qualité n’est plus annoncée sur la seule réponse du catalogue. FreeFlix vérifie que le flux contient réellement une piste vidéo ; si YacineTV ne sert que l’audio ou annonce des qualités sans image, les sources FreeFlix vérifiées prennent le relais.
- **Proxy du direct** : les playlists live sont limitées aux derniers segments encore disponibles, les listes et segments sont retentés en cas de 502/503 passager, et un segment disparu est remplacé par le bord live au lieu de bloquer la lecture.
- **beIN Qatar** : les chaînes beIN Sports 1 à 8 retrouvent une lecture vidéo réelle via les sources de secours vérifiées quand YacineTV est incomplet ; les qualités sans image ne sont plus proposées.

## 3.4.5 — beIN Sports 2 rétabli et 480 fantôme corrigé

### FreeFlix CLI App

- **beIN Sports 2** : quand YacineTV ne répond pas, FreeFlix teste les sources existantes et n’affiche que celles qui répondent réellement, soit les flux vérifiés **1080p** et **480p** de beIN Sports 2 ; les liens morts sont écartés.
- **480 fantôme** : la mesure de qualité garde toute l’adresse du flux, y compris sa query. Un flux FHD ne réutilise plus la mesure 480p d’un autre flux et affiche sa vraie qualité **1080p**.
- **Qualités** : les chaînes beIN Qatar gardent YacineTV en priorité ; en secours, seules les qualités réellement lisibles sont proposées.

## 3.4.4 — beIN Qatar sur YacineTV et téléchargements par lecteur

### FreeFlix CLI App

- **beIN Qatar** : les chaînes beIN Sports 1–9, XTRA, News, English et entertainment disponibles dans YacineTV sont ajoutées comme source vérifiée de secours, avec résolution du flux à la demande et accès IPv4 lorsque le serveur renvoie un ancien miroir en IPv6.
- **Qualités du direct** : toutes les qualités réellement fournies par le flux YacineTV apparaissent dans la fiche de la chaîne et dans le menu Sport / Programme TV. Les anciennes sources Reezn/FreeFlix restent conservées en secours mais ne s’affichent plus quand YacineTV répond, ce qui supprime le 480p fantôme.
- **Chaînes** : un flux `@France` isolé ne se rattache plus à la chaîne Qatar correspondante.
- **Téléchargements** : la feuille de téléchargement montre les qualités lecteur par lecteur, garde toutes les qualités d’un même lecteur, réessaie un lecteur lent et met en avant la qualité choisie dans les réglages.

## 3.4.3 — mise à jour depuis l’accueil, sur tous les systèmes

L’app 3.4.2 n’a jamais été mise en ligne : tout ce qu’elle annonçait est ici.

### FreeFlix CLI App

- **Accueil** : la version installée est toujours visible, et une nouvelle version s’annonce avec « Mettre à jour » et « Plus tard ».
- **Mise à jour en un bouton** : téléchargée, vérifiée, installée puis rouverte. Depuis Android 12, sans écran d’installation ; sur Windows, sans fenêtre ; sur Mac, sans rien glisser.
- **Vérification** à chaque ouverture et au retour dans l’app, même quand GitHub limite les demandes.
- **Pannes** : un fichier abîmé est refusé, un téléchargement coupé reprend où il en était, et la version qui marche reste en place.

### FreeFlix CLI

- **Accueil** : la nouvelle version s’affiche et s’installe depuis le menu.
- **Linux et macOS** : la mise à jour se fait sous tes yeux, puis FreeFlix redémarre seul.

## 3.4.2 — changement de qualité live et mises à jour

### FreeFlix CLI App

- **Live** : le changement de qualité ouvre directement le flux choisi, sans vérification préalable qui échouait sur une connexion lente ; l’attente de démarrage est plus patiente et les vraies erreurs reviennent toujours à la qualité précédente.
- **Mises à jour** : refonte de l’écran et du suivi des mises à jour sur Android, Windows, macOS et Linux, avec une carte dédiée et une meilleure gestion des installateurs.

## 3.4.1 — téléchargements plus complets et nettoyage Cloudflare

### FreeFlix CLI App

- **Téléchargements** : un choix des qualités rassemble les variantes de tous les lecteurs disponibles avant de lancer le téléchargement, avec affichage de la taille estimée.
- **Épisode suivant** : le prochain épisode est repéré plus tôt, préparé en arrière-plan et son lien préchargé avant la fin du visionnage.
- **Lecteurs et liens** : préchargement des liens et des premières pièces amélioré, lecteurs morts masqués plus tôt, et correction de la signature des playlists audio lors des téléchargements HLS.
- **Stabilité** : fermeture Linux plus sûre et divers correctifs d’interface et de rappels.

### FreeFlix CLI

- **Cloudflare** : suppression de la dépendance FlareSolverr devenue inutile ; les pages bloquées sont gérées proprement et un test vérifie que chaque aide `cloudflare.*` appelée existe bien.
- **Sources et lecture** : correctifs sur les extracteurs et la gestion des pages bloquées.
- **Installation et diagnostic** : nettoyage des scripts d’installation, de l’assistant de configuration et de la documentation associée.
- **Tests** : lecture UTF-8 corrigée sous Windows pour les fichiers de version.

## 3.4.0 — chaînes beIN vérifiées, lecteurs vivants et version automatique

### FreeFlix CLI App

- **beIN Sport Qatar / Moyen-Orient** : seules les sources vérifiées de la même chaîne sont gardées, sans doublon de qualité.
  - beIN Sports 1, 2, 4, 5, 8 : `720p` + `480p` ;
  - beIN Sports 3 : `720p` + `576p` + `480p` ;
  - beIN Sports 6, 7, 9 : `720p` seul.
- **Chaînes du direct** : les versions d’une même chaîne par pays, langue, région ou feed restent séparées, et les liens ambigus ou partagés sont masqués.
- **Matchs et guide** : les chaînes françaises n’acceptent que les flux classés en France, celles du Moyen-Orient que ceux classés au Qatar ; le test live couvre désormais 74/74 matchs et 21/21 chaînes lisibles.
- **Lecteurs** : les menus n’affichent plus les lecteurs morts et vérifient ceux qui répondent réellement avant de les proposer.
- **Téléchargements** : une notification prévient quand tous les téléchargements sont terminés, avec un son dédié et sans interrompre un film en cours ; les échecs sont distingués des réussites.
- **Mise à jour locale Linux** : une installation portable se met à jour elle-même en extrayant le paquet publié, sans droits administrateur.
- **Stabilité** : fermeture Linux plus sûre et divers correctifs de lecture et de rappels.

### FreeFlix CLI

- **Lecteurs** : les flux morts sont masqués dans les menus et les flux directs sans lecteur intégré (VixSrc et équivalents) sont analysés correctement.
- **Téléchargements et lecture** : suite de correctifs sur les sources, les analyses de flux et les gestionnaires de lecteurs.
- **Version** : numérotation alignée sur l’application.

### Version et publication

- **`scripts/release_version.py`** : une seule commande change la version partout (application, APK Android, iOS, macOS, Windows, Linux, terminal, documentation, installeurs et `uv.lock`) et vérifie la cohérence avant publication.
- **CI** : les workflows Release et installateurs refusent de publier si une version n’est pas alignée partout.

## 3.3.4 — chaînes, flux et matchs corrigés

### FreeFlix CLI App

- **Chaînes du direct** : chaque version d’une chaîne (pays, région, langue ou feed) devient sa propre chaîne dans son pays. Les liens ambigus ou partagés sont masqués et les sources non qualifiées sont remplacées par la version exacte de la playlist.
- **Matchs et guide** : une chaîne française n’accepte que des flux classés en France, une chaîne du Moyen-Orient que des flux classés au Qatar ; les variantes 4K/8K ou de remplacement ne s’affichent plus sous une chaîne beIN.
- **FreeFlix Sports** : les chaînes d’un match sont retrouvées uniquement par leur identifiant exact, et les qualités affichées restent celles de la chaîne choisie.
- **Fluidité** : ouverture des fiches et des saisons plus rapide grâce au cache, préchargement des liens et de la qualité de départ, et lecture des vidéos qui prépare les morceaux suivants.
- **Rappels de match** : notification avant le coup d’envoi, puis au début du match, avec sonnerie et ouverture directe sur la page.
- **Téléchargements** : les fichiers sont téléchargés en plusieurs parties pour aller plus vite.
- **Affiches et interface** : images Anime-Sama plus nettes, cache d’affiches agrandi, meilleure prise en charge des notifications sur téléphone et ordinateur.

### FreeFlix CLI

- Même numéro que l’application, sans autre changement.

## 3.3.3 — les installateurs de la 3.3.2

- **Tests de l’application** : le test du guide des matchs lit à nouveau les chaînes et les flux comme le fait l’application ; la validation Flutter repasse et les installateurs sont publiés.
- **FreeFlix CLI** : même numéro que l’application, sans autre changement.

## 3.3.2 — les matchs beIN et les chaînes du direct

### FreeFlix CLI App

- **Matchs** : le programme beIN Sports France et Moyen-Orient arrive dans l’application, avec les heures, les affiches, les logos des équipes et le classement par sport.
- **Rappels de match** : une notification prévient avant le coup d’envoi.
- **Télé** : les chaînes `beIN Sports EN 1/2` pointent vers les feeds qataris, les chaînes françaises et du Moyen-Orient sont reconnues, et une chaîne choisie charge ses flux sans jamais basculer vers une autre.
- **Choix du flux** : les flux sont toujours proposés, même quand il n’y en a qu’un, et la lecture démarre sur la chaîne demandée.
- **Chaînes ClearKey** : une clé peut être enregistrée localement dans les Réglages pour afficher les chaînes chiffrées compatibles.
- **Accueil et télé** : cartes de matchs, badges d’équipes et listes de chaînes améliorées.

### FreeFlix CLI

- Même numéro que l’application, sans autre changement.

## 3.3.1 — les vidéos sur iPhone et Mac, et tout plus fluide

### FreeFlix CLI App

- **iPhone et Mac** : le module vidéo était vide dans la 3.3.0. Il est maintenant dans l'application, et la fabrication s'arrête s'il manque.
- **iPhone** : l'affiche de l'accueil monte jusqu'en haut de l'écran.
- **Lecteur sur téléphone** : des boutons plus petits, sur une seule ligne. Le reste est dans « Plus ».
- **Séries** : une fiche ne construit que les épisodes visibles. Les longues saisons s'ouvrent et changent plus vite.
- **Télé** : la télécommande atteint tous les boutons, menus et recherche compris. Les images sont plus légères.
- **Réglages** : un bouton « Faire un don ».

### FreeFlix CLI

- Même numéro que l'application, sans autre changement.

## 3.3.0 — l'application et le terminal, un seul numéro

**FreeFlix CLI App** (l'application, qui passe de 1.0.2 à 3.3.0) et **FreeFlix CLI** (le terminal) sortent maintenant ensemble. Le terminal s'installe seulement par commande : `uv tool install --upgrade freeflix-cli`.

### FreeFlix CLI App

- **Passer l'intro et le générique** : repères calés sur la durée de la vidéo, pour les séries, les animes et les films.
- **Épisode suivant** : il démarre même quand sa recherche finit après la vidéo.
- **Télé** : un lecteur lent n'est plus abandonné pendant qu'il charge. La télécommande passe d'une affiche à l'autre en un appui ; garder OK appuyé ouvre les options.
- **Téléchargements Android** : les images ne se mélangent plus, la vidéo ne se bloque plus.
- **Lecture** : un morceau de son illisible n'affiche plus « Lecture impossible ».
- **Nouveau** : chaînes du monde entier, lecture sur la télé, iPhone, Windows et Linux ARM.

### FreeFlix CLI

- **Direct** : une coupure de connexion ne ferme plus le lecteur. Le flux est relancé tout seul, la fenêtre reste ouverte.
- **Matchs** : la taille affichée est mesurée sur l'image réelle. Sous Windows, les sources qui répondent ne sont plus déclarées mortes.
- **Téléchargements** : quand un lecteur ne donne pas le fichier, les autres sont essayés. Une vidéo à laquelle il manque un passage est refusée, même sans reprise.
- **Erreurs** : une page qui casse ramène à l'accueil au lieu de fermer FreeFlix. Les détails vont dans le journal, plus à l'écran.
- **Installateur Windows** : le mauvais fichier pour le processeur (Intel/AMD ou ARM) est expliqué, et la page de téléchargement proposée.

## 3.2.2 — les matchs tiennent quand le service change d'adresse

- **Matchs** : quand toutes les adresses connues échouent, l'adresse du moment est redemandée au service avant d'abandonner, pour la liste comme pour les flux.
- **Adresse du service** : la demande, refusée jusqu'ici, aboutit de nouveau.

## 3.2.1 — mpv se comporte comme le lecteur de l'application

**Les mêmes touches, la même suite d'épisodes et les mêmes choix retenus, dans le terminal et dans l'application.**

- **Passer l'intro, le résumé et le générique** (`I` ou `Entrée`), avec les repères d'AniSkip, IntroDB et TheIntroDB.
- **Épisode suivant** depuis mpv (`N`, ou tout seul après 8 s à la fin), avec le même lecteur et la même qualité, sans repasser par les menus.
- **Lecteur mort** : le suivant est essayé tout seul.
- **Mémoire** : langue audio et sous-titres par série, volume, volume égalisé (`Y`).
- **Touches de l'application** : 10 s avec `←` `→` `J` `L`, volume avec `↑` `↓`.
- **Démarrage plus rapide**, vidéos cachées derrière une autre extension acceptées.
- **Vidara** (French-Stream « filmoon ») : nouveau lecteur pris en charge.
- **Vidzy** : les films en plusieurs langues, refusés jusqu'ici, se lisent.
- **Téléchargement repris** : une vidéo à laquelle il manque un passage est refusée et reprise proprement, au lieu d'être déclarée terminée.

## 3.2.0 — les lecteurs de l'application arrivent dans le terminal

**Les réparations faites dans l'application desktop et mobile valent aussi pour le CLI.**

- **French-Stream « mov »** (api.moviez.ac) : nouveau lecteur pris en charge. Le ticket de la page est échangé contre le flux.
- **Xpass** : les hôtes qui refusaient les morceaux de vidéo reçoivent maintenant l'`Origin` attendu.
- **Vidzy** : la signature de la première liste est reportée sur toutes les adresses qu'elle contient.
- **Vidéos cachées derrière une image** : le proxy local retire l'image placée devant chaque morceau, que mpv prenait pour la vidéo.
- **Historique partagé** : ouverts en même temps, le terminal et l'application ne s'effacent plus l'un l'autre. Chacun n'écrit que ce qu'il a changé.
- Les listes nommées `master.txt` sont reconnues, les fichiers expirés ne sont plus proposés.

## 3.1.5 — affiches French-Stream et Coflix réparées

**Les listes de résultats affichent enfin les posters de toutes les sources de films.**

- **French-Stream** : la recherche par sitemap ne transportait aucune image. Chaque carte sans poster lit désormais sa page (affiche `dvd-thumbnail`, cache 6 h) ; les saisons héritent aussi de l'affiche.
- **Coflix** : l'index REST complet (séries, pages `/anime/`) n'a pas de posters. Les cartes sans image lisent leur page, en parallèle et avec cache ; les résultats HTML gardent leur affiche.
- **Application Flutter** : la recherche utilise ces résultats enrichis et l'écran de saison French-Stream affiche désormais l'affiche de la série.
- Audit à froid : Anime-Sama, Coflix, French-Manga, French-Stream, GoldenAnime, GoldenMS, HiAnime, Papystreaming et YTS ont 100 % de posters sur les requêtes testées. Les torrents Nyaa restent sans affiche (aucune métadonnée d'affiche dans le flux).
- **1300+ tests** passent ; ruff propre.

## 3.1.4 — lecture CLI réparée, sources bloquées contournées

**Plusieurs causes empêchaient les utilisateurs de lancer un film ; les chemins de repli sont réparés.**

- Aucun lecteur configuré : mpv est choisi automatiquement s'il est installé ; le menu interactif reste disponible sinon (ou si `manual` est forcé).
- French-Stream : l'endpoint de recherche AJAX renvoie 403 ; ajout d'un fallback local sur les sitemaps (cache 6 h) et résolution Vidzy au nouveau format `SRC="https:\/\/..."`.
- Papystreaming : le domaine principal est derrière Cloudflare ; fallback sur les miroirs DLE vivants (`papystreaming.group` / `papystreaminghd.net`) avec résolution TMDB/Cinemeta.
- LuluStream : chaîne de redirection mise à jour (`lulustream` → `luplaylu`) au lieu de l'ancien `luluvdo` mort.
- Doctor : `player: not set` n'est plus un avertissement bloquant lorsque mpv est présent.
- Tests : 1300 tests passent (7 ignorés).

## 3.1.3 — Anime-Sama sur son domaine officiel anime-sama.tv

**`animes-sama.fr` n'est pas le site officiel : c'est un imposteur listé par la page de statut d'Anime-Sama.**

- **Anime-Sama** pointe vers **`anime-sama.tv`**. Une origine `.fr` restée en
  cache est rejetée et remplacée ; les pages `/transfert` (`.to`, `.si`,
  `.org`) et les faux domaines ne sont plus acceptés comme catalogue.
- **Override des portails** : `~/.config/freeflix/source_portal.jsonc` passe
  désormais vraiment avant le fichier embarqué (l'ordre était inversé).
- **Lecteurs Anime-Sama** revus en direct : ansembed, uqload et les miroirs
  Voe aléatoires fonctionnent ; embed4me, dingtezuni, movearnpre, smoothpre,
  sendvid, minochinos et oneupload échouent et sont écartés par l'analyse.
- Recherche, séries, saisons, épisodes, API signée et planning revalidés sur
  `anime-sama.tv`.
- **1283 tests** passent.

## 3.1.2 — Anime-Sama de retour, icônes Nerd agrandies

> **Domaine corrigé en 3.1.3 :** `animes-sama.fr` est un imposteur ; l'officiel
> est `anime-sama.tv`.

- **Anime-Sama de retour.** Le portail `anime-sama.pw` ne sert plus que des
  pages de transfert (`anime-sama.to/transfert`), et l'origine mise en cache
  24 h bloquait toute la source. FreeFlix pointe vers `animes-sama.fr`, valide
  l'origine (et l'auto-répare si le cache est mort), et lit désormais les
  saisons dans les nouveaux liens `<a>` (`panneauAnime()` a disparu) avec
  leurs libellés (« Avec Fillers », « Kai », « FILM »…). Le résolveur signé
  suit le fallback iframe quand `/api/player/resolve` échoue et extrait l'URL
  HLS de la page embed ; le lecteur accepte aussi un HLS/MP4 direct. Recherche,
  saisons, épisodes et lecteurs vérifiés en direct sur Naruto.
- **Icônes Nerd plus grandes (Linux).** FreeFlix installe une règle fontconfig
  (`~/.config/fontconfig/conf.d/99-freeflix-nerd-icons.conf`) qui retire la
  zone privée Unicode d'Arial/Verdana/DejaVu : les icônes tombent sur
  `CaskaydiaCove Nerd Font` (plein-cadratin) sans changer la police de texte.
  Un choix explicite d'icônes emoji n'installe pas la règle. `--doctor`
  affiche une ligne « icon fallback ».
- **1280 tests**, ruff propre.

## 3.1.1 — FrenchStream fs26.lol, recherche robuste, lecteurs et téléchargements

**FrenchStream a changé de domaine et durcit son anti-robot ; la recherche, les lecteurs et les téléchargements suivent.**

- FrenchStream passe à **`fs26.lol`** (`.net`/`.one` en secours). Le jeton
  anti-robot `fsschal` est lu dans la page, mémorisé par domaine et rejoué ;
  une session bloquée est recréée automatiquement.
- Recherche : deux passes avec backoff, bascule de miroir, cache d'une heure et
  débit limité. Un vrai blocage n'est plus présenté comme « 0 résultat » ;
  une recherche réellement vide reste un simple « aucun résultat ».
- Lecteurs : déballage de `fsprotect.link` (uqload, dood, voe, filmoon…),
  ajout du miroir voe `johnfullwonder`, filtrage des hôtes morts
  (trakx, multiup, filemoon).
- Téléchargements : reprise des fragments complets au lieu de tout repurger,
  concurrence adaptée au nombre de téléchargements simultanés, détection des
  MP4 directs sans extension, proxy compatible ffmpeg (`/ts/seg.ts`).
- Batch : une seule vue plein écran (plus de gel entre l'épisode 1 et les
  téléchargements parallèles), chiens de garde anti-blocage et annulation
  immédiate.
- mpv/VLC : le binaire PyInstaller ne transmet plus son `libstdc++` embarqué
  aux outils externes (fini `GLIBCXX_3.4.32 not found`), et VLC est relancé
  avec `--no-one-instance` (plus d'audio sans fenêtre).
- Noms : plus de dossier ni de titre « FROM - Saison 4 - FROM - Saison 4 ».

## 3.1.0 — l'app se met à jour sans re-télécharger l'app

**Une seule installation, puis uniquement le moteur FreeFlix.**

- Application native (Windows, Linux, macOS) : après la première installation,
  la mise à jour télécharge seulement l'**engine FreeFlix** (archive réduite,
  sans WezTerm/ImageMagick/chafa), vérifie son SHA-256, l'installe en
  surcouche utilisateur et redémarre. L'app, WezTerm et les outils restent en
  place.
- Windows : le lanceur natif préfère `<app>\engine\freeflix-engine.exe` ; le
  numéro de version de l'app dans le système est mis à jour.
- Linux/macOS : engine utilisateur dans le dossier de données ; le moteur
  embarqué (AppImage/rpm/deb/.app) le relance au démarrage, sans root et sans
  toucher au paquet ni à la signature.
- Si l'archive engine n'est pas encore publiée, l'écran de mise à jour retombe
  sur l'installateur complet.
- Les installations terminal `uv`/`pip` ne changent pas : mise à jour en place
  via PyPI (petite roue), sans écran de migration.

## 3.0.2 — le terminal reste le défaut, l'app est optionnelle

**Mise à jour en place, sans installer l'app et sans gros téléchargement.**

- Une installation `uv`/`pip` ne montre **plus d'écran de migration** : le
  lancement reste la TUI. La mise à jour se fait comme avant via PyPI (`uv`/
  `pip`), avec une roue de ~1 Mo au lieu de l'installateur complet — la version
  dans le système change sans télécharger WezTerm/ImageMagick.
- L'application WezTerm reste **optionnelle** (`Download FreeFlix` / `--app`) ;
  les paquets natifs sont là pour ceux qui veulent la fenêtre et l'icône.
- Paramètres → Mettre à jour affiche le vrai type d'installation : **RPM**,
  **DEB**, **AppImage**, **.dmg macOS** ou **.exe Windows**. Un paquet Linux
  n'est plus étiqueté « standalone .exe ».
- Le bouton pointe le **bon fichier de la dernière version** (rpm/deb/AppImage/
  dmg/setup.exe) au lieu de la page générique, et la page des releases reste
  affichée en secours.
- Plus de tentative pip/uv sur un binaire figé ; le message « Download the new
  .exe » n'apparaît plus que sur Windows.

## 3.0.1 — l'application est proposée, pas imposée

**La migration 2.7 → 3.0 respecte le choix de l'utilisateur.**

- Au premier lancement d'une installation terminal, un écran **unique** propose :
  ouvrir l'app maintenant, télécharger l'app pour son système, ou **rester dans
  le terminal**. Ce choix est mémorisé : plus de relance intempestive.
- Le mode forcé de la 3.0.0 est supprimé. Rester dans le terminal est une
  option de premier rang ; l'ancienne interface reste entièrement utilisable.
- L'app reste recommandée (WezTerm/icône/ImageMagick/chafa embarqués) ; si
  WezTerm est déjà présent, « ouvrir l'app » est immédiat.
- Windows : chafa par défaut et embarqué, sixel/iTerm2 sur choix explicite.

## 3.0.0 — migration forcée des installs terminal (2.7 → 3.0)

**Les utilisateurs 2.7.x qui passent en 3.0 doivent installer l'application : l'ancienne interface n'est plus proposée.**

- Un `freeflix` nu (sans argument) sur une installation **non packagée**
  ouvre **WezTerm s'il est disponible** (système, managé ou packagé).
- Si WezTerm est **absent** (ou pas de bureau graphique), un écran bloquant
  propose uniquement : installer l'application pour l'OS, ou quitter. Pas de
  « continuer dans le terminal », et pas de téléchargement automatique d'un
  WezTerm de secours.
- `freeflix --cli` (ou `--classic`) reste l'échappatoire explicite pour les
  serveurs, SSH et Termux ; Android/Termux garde automatiquement la TUI.
- `freeflix --migrate` affiche l'état, l'URL versionnée et la commande
  d'installation ; `--doctor` ajoute une ligne `app migration`.
- Les URL de téléchargement utilisent le **tag exact** (les pré-releases ne
  sont pas `latest` sur GitHub) et choisissent `.rpm`/`.deb`/.AppImage selon
  la distribution.
- L'avertissement « ancienne installation qui masque l'app » ne s'applique
  plus qu'au binaire packagé : une install `uv` n'est plus accusée d'être sa
  propre ombre. Il s'affiche aussi quand l'icône lance la TUI.
- **Windows : chafa par défaut.** L'installateur embarque le binaire chafa
  officiel ; `auto` rend les pochettes en blocs Unicode (WezTerm Windows ne
  rend pas le sixel de façon fiable). Le sixel/iTerm2 reste disponible si
  l'utilisateur le choisit explicitement.
- Le paquet natif reste inchangé : son icône lance WezTerm, la migration ne
  s'applique qu'aux installations terminal.

## 2.8.0rc3 — Windows : rendu iTerm2 (plus d'écran noir)

**Le sixel de WezTerm sous Windows est un problème upstream (issues #5222 et
#5758) : le terminal accepte les octets mais ne les rend pas.** La zone
d'aperçu restait donc noire, et la page détail n'affichait plus rien.

- Sous **Windows + WezTerm**, les pochettes passent par le protocole
  **iTerm2 inline-image**, que WezTerm rend de façon fiable. Le sixel reste
  utilisé sous Linux/macOS (et Windows Terminal s'il le confirme).
- L'aperçu et la page détail utilisent le même payload ; l'aperçu reste net
  et se repositionne comme avant.
- Le titre natif de la console est aussi posé (`SetConsoleTitleW`) en plus de
  l'OSC : la barre de titre affiche FreeFlix, pas le dernier outil lancé.
- L'installateur ferme une ancienne instance (rc1/rc2) avant de remplacer le
  moteur : sinon Windows garde l'ancien `freeflix-engine.exe` verrouillé et
  l'ancien code continue de tourner.
- ImageMagick reste embarqué (magick.exe + SIXEL, et PNG pour iTerm2) ; la
  version rc2 corrigeait déjà la détection, l'aperçu, le mode binaire et le
  titre.

## 2.8.0rc2 — correctif Windows sixel

**Les pochettes redeviennent du vrai sixel dans l'application Windows.**

- **Détection** : WezTerm n'exporte pas `WT_SESSION` (c'est Windows Terminal).
  L'ancien test ne croyait au sixel que sous Windows Terminal, donc dans notre
  propre fenêtre WezTerm `auto` choisissait chafa — et l'aperçu restait vide.
  WezTerm est maintenant reconnu comme terminal sixel natif sur toutes les
  plateformes.
- **Aperçu** : la boucle de l'écran d'aperçu était réservée à POSIX (`termios`),
  donc Windows ne peignait jamais l'overlay sixel. Elle utilise désormais le
  même lecteur de touches temporisé (`msvcrt`) sur Windows, avec repaint après
  chaque frame ; l'aperçu affiche les pixels comme sur Linux/macOS.
- **Écriture binaire** : sous Windows le descripteur CRT est en mode TEXTE ;
  les `\n` du payload sixel devenaient `\r\n` et corrompaient l'image.
  L'écriture bascule en BINARY puis restaure le mode.
- **ImageMagick embarqué** : l'installateur Windows contient le build portable
  officiel (magick.exe + ses XML) et l'application le préfère. Plus besoin de
  winget ni d'une installation séparée pour encoder le sixel.
- **Titre de fenêtre** : le moteur nomme la fenêtre « FreeFlix » même lancé
  sans argument (le lanceur Windows ne passe pas `--app`), et les outils
  (ImageMagick/chafa) tournent dans une console cachée : leur
  `SetConsoleTitle()` ne remplace plus le titre par « magick ».
- **Aperçu chafa** : le cache de texte du repli blocs était cassé depuis le
  passage « sixel only » ; il est réparé (utile si ImageMagick manque).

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
