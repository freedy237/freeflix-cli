# Plateformes de streaming & sources FreeFlix — analyse produit, UX et design

> **Date** : 14 décembre 2026. **Périmètre** : grandes plateformes internationales et francophones + les sources exploitées par FreeFlix 3.1.1.
> Les prix, catalogues, nombres d'écrans et disponibilités varient selon le pays et changent souvent : ils sont donnés à titre indicatif, tels que vérifiés en décembre 2026. Les fonctionnalités « produit » (profils, reprise, téléchargements, 4K, etc.) sont regroupées par famille pour être comparables.
> Sources externes : voir §4. Code FreeFlix : `src/freeflix_cli/` (version 3.1.1).

---

**Sommaire** : 0. Synthèse · 1. Les grandes plateformes · 2. FreeFlix (sources et fonctionnalités) · 3. Opportunités prioritaires · 4. Sources.

## 0. Synthèse en 10 points

1. **Trois modèles cohabitent** : abonnement premium sans publicité (Netflix Premium, Disney+ Premium, Apple TV, Max Ultimate, Crunchyroll), palier avec publicité moins cher (Netflix avec pub selon pays, Disney+ Standard with Ads, Prime Video avec pub, Max With Ads, Peacock Premium, Paramount+ Essential), et gratuit financé par la pub (Tubi, Pluto TV, YouTube, ARTE côté public).
2. **Les bundles sont devenus le nerf de la guerre** : Disney+ + Hulu + ESPN, Prime comme super-bundle Amazon, Max + B/R Sports, Canal+ + beIN/HBO Max/Apple TV+ ; les plateformes vendent moins un catalogue qu'un abonnement à plusieurs services.
3. **Le partage de compte est verrouillé** : Netflix définit le « foyer » et vend des membres supplémentaires ; les autres suivent avec des règles de foyer/profils.
4. **Le direct et le sport sont le nouveau terrain de différenciation** : Netflix (NFL, WWE, boxe), Prime Video (NFL, NBA, UEFA selon pays), Max/B/R Sports, Disney+/ESPN, Apple TV (MLS, baseball), Canal+ (sport, cinéma, chaînes exclusives).
5. **Les jeux vidéo sont devenus un accessoire d'abonnement** : Netflix Games (jeux mobiles inclus), Crunchyroll Game Vault, Prime Gaming, Apple Arcade via Apple One.
6. **La personnalisation est le cœur de l'UX** : profils, « Continuer à regarder », « Ma liste », recommandations, Top 10, hubs par marque/genre, reprise multi-appareils. Le design « rails horizontaux + héros » domine.
7. **La qualité est un levier de prix** : 4K/HDR/Dolby Atmos et téléchargements sont souvent réservés au palier haut (Netflix Premium, Disney+ Premium, Max Ultimate, Canal+ 4K, Crunchyroll Ultimate).
8. **L'accessibilité et le contrôle parental sont devenus des fonctionnalités de base** : sous-titres/SDH, audio-description, profils enfants, PIN, limitations d'âge, mode kids.
9. **FreeFlix est l'anti-plateforme** : gratuit, sans pub, sans compte, multi-sources, terminal, téléchargements, reprise, sport en direct, AniList, mises à jour automatiques. Sa force est l'agrégation et la légèreté ; sa faiblesse est le produit (pas de profils, recommandations, rails, watchlist unifiée, parental, accessibilité, social).
10. **La priorité pour FreeFlix** : transformer sa richesse de sources en vraie expérience produit — accueil en rails (« Continuer », « Ma liste », « Nouveautés », « Planning », « Match »), page détail façon plateforme, recommandations locales, profils/parental, reprise/épisode suivant automatiques, accessibilité. Le reste (jeux, TV live généraliste, publicité) est hors sujet ou secondaire.

---

## 1. Les grandes plateformes

### 1.1 Tableau comparatif

| Plateforme | Modèle / offres | Points forts | Différenciateur | Signature UX / design |
|---|---|---|---|---|
| **Netflix** | Mobile / Basic / Standard / Premium ; palier avec pub selon pays ; 1 à 4 écrans | Originals, volume, recommandation, notoriété | Le « réflexe » du streaming ; jeu mobile + direct (NFL, WWE, boxe) | Rouge/noir, profils-avatars, héros cinématographique, rangées, Top 10 |
| **Disney+** | Standard with Ads / Standard / Premium ; 4 écrans ; bundles Hulu et ESPN | Marques Disney, Pixar, Marvel, Star Wars, Nat Geo, Star ; famille | Hubs de marques + bundles Hulu/ESPN | Bleu nuit, héros coloré, hub par marque, mode enfant |
| **Prime Video** | Inclus dans Prime ou seul ; pub par défaut (option sans pub) | Catalogue, sport, X-Ray, chaînes, location/achat | Écosystème Amazon + X-Ray/IMDb + sport | Sombre, X-Ray en surimpression, badges « Inclus avec Prime », sport |
| **Max (HBO Max)** | With Ads / Ad-Free / Ultimate Ad-Free ; 2 à 4 écrans ; B/R Sports | HBO, DC, Warner, Adult Swim, CNN, sport | Prestige HBO + sports add-on + 4K Ultimate | Sombre premium, hubs, sport, grande image |
| **Apple TV (ex TV+)** | Abonnement unique, sans pub ; 6 écrans | 4K HDR/Dolby Vision/Atmos, accessibilité, Apple Originals | Qualité > quantité, écosystème Apple, Family Sharing | Minimaliste/éditorial, « Up Next », grande typographie |
| **Crunchyroll** | Free (pub) / Fan / Mega Fan / Ultimate Fan ; 1 à 6 écrans | Anime, simulcasts, VF/VOSTFR, doublages | Spécialiste anime + communauté/événements | Coloré, saisons/simulcasts, gros visuels anime |
| **Canal+** | Pay-TV + streaming, bouquets/options ; multi-écrans | Sport et cinéma en direct, chaînes exclusives | Chaînes premium + bundles + marché africain | Noir/blanc, grille TV/EPG, sport, replay |
| **ARTE** | Gratuit, sans pub, sans abonnement | Documentaires, cinéma, culture, 6 langues | Service public européen, éditorial, gratuit | Éditorial, sobre, catégories, ARTE Concert |
| **YouTube** | Gratuit avec pub ; Premium (sans pub, hors ligne, musique) | UGC, recherche, recommandations, créateurs | Le plus grand catalogue vidéo, gratuit, live | Flux/recherche, Shorts vertical, autoplay, créateurs |

**Autres plateformes notables** : Paramount+ (Essential/Premium, CBS/Showtime/Star Trek/Nickelodeon, sport en direct), Peacock (NBC/Bravo/WWE, Premier League, NFL, 50+ chaînes), Hulu (États-Unis, à la demande + Live TV, bundle Disney+/ESPN), Tubi et Pluto TV (gratuits, financés par la pub, chaînes FAST), ADN (anime français, simulcast H+1, VF, multiprofil), MUBI (cinéma d'auteur, rotation 30 jours), Molotov (TV live/replay française, cloud DVR), France.tv (service public gratuit), Showmax (Afrique : VOD sans pub + Premier League), Canal+ Afrique (bouquets 300+ chaînes, 4K optionnel).

### 1.2 Fiches détaillées

#### Netflix

**Fonctionnalités clés**
- Abonnements Mobile / Basic / Standard / Premium ; 1, 1, 2 ou 4 écrans simultanés ; 480p, 720p, 1080p puis 4K + HDR sur Premium ; téléchargements 1/1/2/6 appareils ; membres supplémentaires hors foyer ; offre avec publicité selon les pays (souvent le palier d'entrée) [1][2].
- Profils multiples (dont profils enfants), contrôle parental/PIN, maturité, historique, « Ma liste », « Continuer à regarder », Top 10, recommandations, catégories, bandes-annonces, « Passer l'intro », épisode suivant, téléchargements, audio spatial (Premium), plusieurs pistes audio/sous-titres.
- **Jeux mobiles** inclus dans l'abonnement (catalogue en croissance, ~100 titres en 2026 selon la presse spécialisée) [3].
- **Direct** : NFL, WWE, boxe, festivals d'humour [4].
- Présent sur TV, mobile, web, consoles ; le foyer est la cellule de partage ; les membres hors foyer sont payants [1].

**Particularité & popularité**
Netflix reste le « standard » : originals mondiaux, volume, algorithme de recommandation, marque culturelle, prix d'entrée accessible (pub), et expansion vers le jeu et le direct pour retenir les abonnés. La plateforme vend moins un catalogue qu'une habitude : on ouvre Netflix sans savoir quoi regarder.

**Ergonomie / UX**
Sélection du profil au lancement ; homepage en grandes rangées (« Continuer à regarder », « Top 10 », « Nouveautés », « Ma liste ») ; lecture automatique des bandes-annonces (parfois critiquée) ; boutons « Passer l'intro »/« Épisode suivant » ; recherche simple ; téléchargements intégrés au mobile ; navigation TV pensée pour la télécommande.

**Design**
Rouge/Noir, typographie forte, héros cinématographique plein écran, avatars de profils, vignettes horizontales, Top 10 numéroté, interface minimaliste qui s'efface devant les images. La marque est immédiatement reconnaissable, même sans logo.

**À reprendre pour FreeFlix**
Multi-profils, rail « Continuer à regarder », Top 10/trending, « Ma liste » unifiée, « Passer l'intro »/enchaînement automatique, recommandations basées sur l'historique.

---

#### Disney+

**Fonctionnalités clés**
- Offres Standard with Ads, Standard, Premium ; jusqu'à 4 écrans ; 4K/HDR/Dolby Atmos sur Premium ; téléchargements ; profils (dont enfants) et contrôle parental ; Hulu on Disney+ aux États-Unis (avec abonnement Hulu valide) ; bundles Disney+/Hulu, Disney+/Hulu/ESPN Unlimited [5][6][7].
- Contenu : Disney, Pixar, Marvel, Star Wars, National Geographic, Star (divertissement général hors États-Unis), originals ; hubs par marque ; ESPN pour le sport via les bundles.
- « Continuer à regarder », liste, recommandations, catégories, recherche, appareils variés, mode enfant.

**Particularité & popularité**
Les franchises sont l'aimant : Marvel, Star Wars, Disney/Pixar, Nat Geo, et la famille. Disney+ a inventé le « hub de marque » comme navigation et s'appuie sur les bundles (Hulu/ESPN) pour élargir l'audience. Le catalogue familial et l'offre avec pub le rendent accessible.

**Ergonomie / UX**
Navigation par marques (Disney, Pixar, Marvel, Star Wars, Nat Geo, Star) ; profils et mode enfant très visibles ; parcours simple ; intégration Hulu dans Disney+ ; bundles mis en avant ; contrôle parental directement dans le profil ; lecture et reprise classiques.

**Design**
Bleu nuit/Noir, identité par marque (couleurs et logos dédiés), héros coloré, cartes arrondies, ambiance « family-friendly ». Le hub remplace la rangée générique : on entre par une marque, pas par un genre.

**À reprendre pour FreeFlix**
Des « hubs » par genre/source (Anime FR, Anime VO, Films, Séries, Sport), le mode enfant/parental, et une navigation par marque/source plutôt qu'une liste plate.

---

#### Prime Video

**Fonctionnalités clés**
- Inclus dans Amazon Prime ou abonnement autonome ; publicité par défaut (option payante sans pub) ; profils multiples et profils enfants ; contrôle parental ; téléchargements sur mobile, Fire, Windows et Mac ; 4K/HDR/Dolby Atmos sur titres compatibles [8].
- **X-Ray** : casting, anecdotes, informations sur la scène, musique, liens IMDb ; intégration IMDb.
- **Channels** : chaînes/abonnements additionnels (selon pays) ; location et achat de films/séries ; sport en direct (NFL, NBA, UEFA, WNBA, NWSL, tennis selon les marchés) ; Prime Gaming ; liste, reprise, recommandations ; appareils multiples.

**Particularité & popularité**
Prime Video n'est pas qu'un service : c'est une extension d'Amazon. Le bundle Prime, la richesse du catalogue, le sport, X-Ray/IMDb et la location/achat lui donnent une portée unique. La publicité par défaut et la complexité de l'interface sont le prix à payer.

**Ergonomie / UX**
Interface dense : mélange inclus/location/achat/chaînes ; badges « Inclus avec Prime » ; X-Ray en surimpression pendant la lecture ; hub sport ; profils et contrôle parental ; recherche et recommandations. Puissante mais parfois confuse.

**Design**
Sombre, dominante bleue/gris, vignettes chargées, X-Ray et IMDb comme couches d'information, badges de prix/location, hub sport. L'interface met en avant les contenus et les offres, au risque de la surcharge.

**À reprendre pour FreeFlix**
Un équivalent X-Ray (casting, année, genres, source, qualité du flux, durée, notes) ; un hub sport (Match) ; des badges clairs (« inclus », « gratuit », « qualité »).

---

#### Max (HBO Max)

**Fonctionnalités clés**
- With Ads, Ad-Free, Ultimate Ad-Free ; 2, 2 ou 4 écrans ; 1080p, 1080p, puis 4K UHD + Dolby Atmos ; téléchargements 0, 30 ou 100 titres ; add-on **B/R Sports** (9,99 $/mois ; inclus temporairement selon offres) [9][10].
- Contenu HBO, Max Originals, DC, Warner Bros., Adult Swim, Cartoon Network, CNN, TCM ; sport (NHL, MLB, NCAA, AEW, soccer selon marchés) ; profils/enfants ; reprise, liste, hubs, recommandations ; 4K et téléchargements réservés au palier Ultimate.

**Particularité & popularité**
Le prestige HBO (« Succession », « The Last of Us », « House of the Dragon »), DC/Warner, et un add-on sportif. Max vend une expérience premium, avec un palier Ultimate qui cumule 4K, Atmos et le plus grand nombre de téléchargements.

**Ergonomie / UX**
Hubs (HBO, DC, Warner, TCM, sport), grande image, navigation cinématographique, paliers très lisibles (2/2/4 écrans, 1080p/4K, 0/30/100 téléchargements). La grille tarifaire est presque une fiche produit.

**Design**
Bleu nuit/noir, identité HBO, typographie premium, grandes affiches, hubs, ruban sport. L'interface est plus « cinéma » que « catalogue ».

**À reprendre pour FreeFlix**
La présentation « premium » d'une fiche (grande affiche, synopsis, genres, distribution), les hubs thématiques, et la lisibilité des paliers/qualités.

---

#### Apple TV (ex Apple TV+)

**Fonctionnalités clés**
- Abonnement unique, sans publicité ; jusqu'à 6 flux simultanés ; 4K HDR / Dolby Vision / Dolby Atmos ; téléchargements sur mobile ; partage familial (jusqu'à 6) ; accessibilité poussée (sous-titres/SDH, audio-description, descriptions) [11][12].
- Apple Originals uniquement (pas de catalogue tiers dans l'abonnement) ; sport via MLS Season Pass et Friday Night Baseball ; l'app Apple TV agrège aussi des chaînes (Paramount+, etc.) et l'achat/location ; « Up Next », « Watch Now », liste, reprise ; SharePlay (regarder ensemble sur l'écosystème Apple) ; disponible sur les appareils Apple, Android, web, TV.

**Particularité & popularité**
Qualité > quantité : peu de titres mais des originals très primés, une image 4K/HDR de référence et une expérience sans pub. L'écosystème Apple et le partage familial fidélisent ; le prix élevé et le catalogue limité sont les limites.

**Ergonomie / UX**
« Up Next » comme colonne vertébrale, navigation minimaliste, grande qualité editoriale, accessibilité intégrée, intégration parfaite aux appareils Apple. Le web est décrit comme plus austère par la presse [12].

**Design**
Minimaliste, éditorial, typographie soignée, grandes images, peu de chrome, blanc/noir. La marque s'efface devant les originals.

**À reprendre pour FreeFlix**
« Up Next »/reprise, l'accessibilité (contrastes, audio-description, sous-titres), la présentation éditoriale d'une fiche, et le partage familial (profils).

---

#### Crunchyroll

**Fonctionnalités clés**
- Free (pub, catalogue limité), Fan, Mega Fan, Ultimate Fan ; 1, 4 ou 6 flux simultanés ; téléchargements hors ligne sur les offres payantes ; **Game Vault** (jeux) sur Mega/Ultimate ; sans pub sur les offres payantes [13][14].
- Simulcasts d'anime (épisodes diffusés au plus près du Japon), sous-titres et doublages, catalogue anime très large, saisons, classements, boutique, manga (selon régions), Crunchyroll Game Vault, Anime Awards, actualités ; applications mobile/TV/console ; liste et reprise.
- Prix en hausse en 2026 (ex. Allemagne : Fan 8,99 €, Mega Fan 11,99 €) [13].

**Particularité & popularité**
Le spécialiste : le plus grand catalogue anime, les simulcasts, les VF/VOSTFR et les doublages, une communauté et des événements. La segmentation Fan/Mega/Ultimate est lisible (écrans, téléchargements, jeux).

**Ergonomie / UX**
Navigation anime-first : saison en cours, simulcasts, populaires, nouveaux, genres, recherche ; listes et reprise ; applications sur consoles et TV. Le catalogue est dense mais cohérent.

**Design**
Coloré, visuels anime, branding saisonnier, pages de séries riches, classements. L'identité « otaku » est assumée.

**À reprendre pour FreeFlix**
Le rail « simulcasts/planning » (déjà présent via Anime-Sama), les badges VF/VOSTFR/VO, les filtres par genre/saison, et les pages de série riches.

---

#### Canal+

**Fonctionnalités clés**
- Pay-TV + streaming : chaînes en direct (Canal+, Ciné+, Sport, Séries, Docs, Kids, etc.), replay, 4K, téléchargements (30 jours sur l'appareil ; 48 h après le début de la lecture), « Continuer à regarder », retour en arrière/EPG (8 h sur certaines chaînes), multi-écrans [15].
- Bouquets/options : sport, cinéma, séries, documentaires, jeunesse ; options partenaires (beIN Sports, HBO Max, Apple TV+, selon marché) ; en Afrique, offres « Tout Canal+ » (300+ chaînes TV/radio, options 2 écrans Full HD ou 4 écrans 4K UHD) [16].

**Particularité & popularité**
Le sport et le cinéma en direct, les chaînes exclusives, et une logique de bouquet payant. Canal+ est historiquement le pay-TV premium francophone ; en Afrique, l'offre « Tout Canal+ » et les options 4K/2 écrans sont un produit de masse.

**Ergonomie / UX**
Orientée direct : grille TV/EPG, replay, retour en arrière, reprise du direct, téléchargements, 4K. L'app mobile/TV prolonge l'expérience décodeur.

**Design**
Noir/blanc premium, grille EPG, codes du sport et du cinéma, chaînes comme unités de navigation. Moins « algorithme », plus « programmation ».

**À reprendre pour FreeFlix**
Un vrai hub sport avec EPG, rappels et scores (au-delà du football), et la logique « bouquet » de sources (regrouper les providers par univers).

---

#### ARTE

**Fonctionnalités clés**
- Gratuit, sans pub, sans abonnement ; direct et replay (7 à 90 jours selon programme) ; catégories (actualité/société, cinéma, séries/fictions, culture/pop, ARTE Concert, sciences, voyages, histoire) ; ARTE Concert (concerts en direct) ; 6 langues (FR, DE, EN, ES, IT, PL) ; applications [17].
- Curation éditoriale, pas de profils/recommandations algorithmiques ; service public.

**Particularité & popularité**
Le service public européen : qualité documentaire et cinéma, gratuité totale, sans pub, multi-langues, ligne éditoriale forte. Sa limite est la fenêtre de replay et l'absence de personnalisation.

**Ergonomie / UX**
Éditoriale : catégories, collections, coups de cœur, pas de flux infini. On choisit un programme, pas un « feed ».

**Design**
Sobre, typographique, culturel, identité ARTE forte, peu de couleurs, grandes images. L'opposé du « catalogue infini » des plateformes commerciales.

**À reprendre pour FreeFlix**
Des collections éditoriales (« Choix de la rédaction », « Chef-d'œuvre du mois »), la multi-langue, et la mise en avant de la curation plutôt que du volume.

---

#### YouTube

**Fonctionnalités clés**
- Gratuit financé par la pub ; **YouTube Premium** : sans pub, téléchargements hors ligne, lecture en arrière-plan, YouTube Music, « téléchargements intelligents » [18].
- Shorts (vertical), live, chaînes/abonnements, commentaires, playlists, « Regarder plus tard », recommandations, 4K/HDR, sous-titres/auto-traduction, chapitres, chat live, memberships/Super Chat, YouTube Kids, YouTube TV (États-Unis).

**Particularité & popularité**
L'UGC et la recherche : n'importe qui peut publier, n'importe qui peut trouver. Le moteur de recommandation et la gratuité en font le plus grand service vidéo au monde. Les créateurs et la musique (YouTube Music) sont les piliers.

**Ergonomie / UX**
Recherche-first, flux infini, Shorts verticaux, autoplay, « À suivre », historique, abonnements, chapitres. Pensé pour l'engagement et le mobile.

**Design**
Recherche/feed, vignettes, vertical mobile, publicité, pages créateurs. Moins « cinéma », plus « flux ».

**À reprendre pour FreeFlix**
Les recommandations (« À suivre »), les chapitres/skip intro, les sous-titres traduits, et la recherche/filtres.

---

### 1.3 Les autres plateformes (tableau)

| Plateforme | Modèle | Force / particularité | UX/design |
|---|---|---|---|
| **Paramount+** | Essential (pub) / Premium (sans pub, Showtime, téléchargements) ; dès ~8,99 $ [19] | CBS, Showtime, Star Trek, Nickelodeon, MTV, sport (NFL, UFC, UCL) ; 3 appareils | Catalogue CBS/Showtime, hubs, live TV |
| **Peacock** | Premium (7,99 $, pub) / Premium Plus (13,99 $, sans pub, téléchargements, NBC local) [20] | NBC/Bravo/WWE/Universal, NFL, Premier League, Big Ten, 50+ chaînes | Chaînes « always-on », live, NBC |
| **Hulu** | À la demande (avec/sans pub) + Hulu + Live TV (~99,99 $) ; bundle Disney+/ESPN [21] | TV du lendemain, originals, 100+ chaînes en live, sport | TV live + à la demande, marque verte |
| **Tubi** | Gratuit, financé par la pub | Films/séries, chaînes live, originals ; découverte « TikTok-like » sur mobile [22] | Flux, catégories, mobile |
| **Pluto TV** | Gratuit, FAST | Des centaines de chaînes linéaires + à la demande, sans compte | Zapping, grille de chaînes |
| **ADN** | Premium 6,99 €/mois (HD, VF, simulcast H+1, multiprofil, hors ligne) / Starter 3,99 € (480/720p, 1 profil, hors ligne) [23] | Anime français, simulcast, VF/VOSTFR, sans pub | Catalogue anime, profils |
| **MUBI** | Abonnement, sans pub | Cinéma d'auteur, rotation de 30 jours, téléchargements, MUBI GO | Éditorial, affiches, curation |
| **Molotov** | TV live/replay française ; Extended 10,99 € (130+ chaînes, cloud, contrôle du direct, 4 écrans, UE) [24] | Chaînes françaises, replay, enregistrement cloud | Grille TV, zapping, cloud DVR |
| **France.tv** | Gratuit, service public | Direct/replay, séries, docs, jeunesse ; sans pub | Éditorial, replay, jeunesse |
| **Showmax** | VOD sans pub + sport (Premier League, Betway Premiership) [25] | Afrique : séries, films, originals, sport, téléchargements, économie de données | Mobile-first, sport, downloads |
| **Canal+ Afrique** | Tout Canal+ 25 000 FCFA/mois ; options 2 écrans HD / 4 écrans 4K [16] | 300+ chaînes TV/radio, sport, cinéma, séries, jeunesse, info | Bouquet, EPG, décodeur/app |

### 1.4 Tendances transverses (ce qui structure le marché en 2026)

1. **La pub revient partout** : paliers « avec pub » moins chers, mais aussi pub dans le direct (Disney+, sport) et dans les services gratuits (Tubi, Pluto, YouTube). La pub devient un choix de prix, pas une exception.
2. **Les bundles** : Disney+/Hulu/ESPN, Prime comme super-bundle, Max + B/R, Canal+ + beIN/HBO Max/Apple TV+. Les plateformes cherchent à devenir le point d'entrée unique du foyer.
3. **Le verrouillage du partage de compte** : foyer, membres supplémentaires, profils. Netflix a montré la voie ; les autres suivent.
4. **Le direct et le sport** : drogues dures de la rétention (NFL, NBA, football, WWE, boxe, F1/MotoGP pour Canal+). Le sport justifie un abonnement à lui seul.
5. **Jeux et services annexes** : Netflix Games, Crunchyroll Game Vault, Prime Gaming, Apple Arcade ; les plateformes veulent occuper le temps d'écran au-delà de la vidéo.
6. **Premiumisation de la qualité** : 4K, HDR, Dolby Atmos, audio spatial et téléchargements sont des leviers de montée en gamme (Netflix Premium, Disney+ Premium, Max Ultimate, Crunchyroll Ultimate, Canal+ 4K).
7. **Personnalisation et découverte** : profils, « Continuer à regarder », Top 10, recommandations, hubs ; l'algorithme est un produit à part entière.
8. **Accessibilité et parentalité** : sous-titres/SDH, audio-description, profils enfants, PIN, classification ; devenus des exigences de base.
9. **Multi-appareils et continuité** : commencer sur mobile, reprendre sur TV ; téléchargements ; synchronisation de la progression.
10. **Design « content-first »** : grandes images, héros, rails, sombre par défaut, marque forte mais discrète, navigation TV télécommande, mobile-first pour le vertical (Shorts, TikTok-like).

### 1.5 Ce qui rend une plateforme populaire (lecture synthétique)

- **Le contenu exclusif** : originals et franchises (Netflix, Disney+, HBO/Max, Apple Originals, Crunchyroll).
- **La commodité** : un abonnement, une app, tous les appareils, reprise, téléchargements.
- **La recommandation** : réduire la fatigue de choix ; le Top 10 et « Continuer » sont devenus des réflexes.
- **Le prix** : palier avec pub, bundle, offre famille, gratuit (Tubi/Pluto/YouTube/ARTE).
- **Le sport et le direct** : la raison de ne pas résilier (Canal+, Prime, Max, Disney+/ESPN, Apple).
- **La marque et la culture** : Netflix, HBO, Disney, ARTE, Crunchyroll sont des marques culturelles avant d'être des catalogues.
- **L'écosystème** : Amazon Prime, Apple One/Family Sharing, Canal+ bouquet/opérateur, Showmax/Canal+ Afrique pour le marché africain.
- **La confiance/l'habitude** : interface stable, pas de risque de contenu, service client, facturation claire.

### 1.6 Patterns UX/design à retenir

- **Accueil** : héros (1 contenu), rails horizontaux, « Continuer à regarder », « Ma liste », « Top 10 », « Nouveautés », « Parce que vous avez regardé… ».
- **Profils** : sélection au lancement, avatars, enfants, contrôle parental, reprise/historique/liste par profil.
- **Fiche détail** : affiche/héros, titre, année, genres, note, synopsis, casting, actions (Lire/Reprendre, Télécharger, Ma liste, Partager), épisodes/saisons, similaires.
- **Lecture** : reprise, épisode suivant, skip intro, choix audio/sous-titres, qualité, plein écran, saut de générique, autoplay.
- **Téléchargements** : qualité, taille, gestion du stockage, suppression, smart downloads, hors ligne.
- **Recherche** : multi-entités (films, séries, personnes), filtres (genre, année, langue, qualité), suggestions, historique.
- **Enfants/parental** : interface simplifiée, limites d'âge, PIN, temps d'écran.
- **Accessibilité** : contrastes, sous-titres/SDH, audio-description, navigation clavier/télécommande, lecteurs d'écran.
- **Design** : sombre par défaut, accent de marque, grandes images, peu de chrome, animations discrètes, typographie hiérarchisée, cohérence multi-appareils.
- **Mobile** : vertical (Shorts), téléchargements, lecture en arrière-plan, reprise, notifications.
- **TV** : navigation télécommande, focus visibles, chargement rapide, autoplay, saisie vocale/clavier.

---

## 2. FreeFlix — inventaire des sources et des fonctionnalités

### 2.1 Les sources (registre 3.1.1)

| Source | Catégorie | Langues (contenu) | Contenu | Particularités | Ce que FreeFlix en fait |
|---|---|---|---|---|---|
| **Anime-Sama** | Anime / manga | FR, EN | Anime, films animés, scans | VF/VOSTFR/VO multi-langues (vostfr, vf, vj, vcn, vqc, vkr, va, vf1, vf2), planning hebdomadaire, suivi de séries, API de lecteurs signés | Recherche, saisons, langues, épisodes, planning, suivis, AniList, téléchargements |
| **French-Anime / French-Manga** | Anime | FR | Anime | VF/VOSTFR, langues, épisodes, lecteurs | Recherche, langues, épisodes, lecture, téléchargements |
| **HiAnime** | Anime | EN | Anime sub + dub | HLS direct, plusieurs serveurs, recherche, épisodes | Recherche, épisodes, flux, sous-titres |
| **GoldenAnime** | Anime | EN, FR | Anime VO + sous-titres | Agrégateur de plusieurs extracteurs (Sudatchi, HiAnime, AniZone, Animetsu, AllAnime), métadonnées AniList/IMDb, sous-titres | Recherche, épisodes, flux, sous-titres |
| **Nyaa** | Anime (torrents) | EN | Releases anime haute qualité | Recherche/filtres, seeders/qualité, magnet, téléchargement aria2 ou lecture pendant le téléchargement | Recherche, téléchargement, lecture pendant téléchargement |
| **GoldenMS** | Films / séries | EN | Films et séries | Métadonnées Cinemeta/Stremio, multiples sources (Videasy, VidLink…), qualités, sous-titres, saisons/épisodes | Recherche, fiches, épisodes, flux, sous-titres |
| **YTS / EZTV** | Films / séries (torrents) | EN | Derniers films EN, séries via EZTV | Recherche, qualités 720/1080/2160, tailles, seeders, magnet | Recherche, listes, téléchargement/lecture |
| **French-Stream** | Films / séries | FR | Séries et films français | Recherche paginée, saisons, langues, lecteurs, anti-bot/miroirs fs26 | Recherche, saisons, épisodes, lecture, téléchargements, reprise |
| **Papystreaming** | Films / séries | FR (recherche) / VO selon sources | Films et séries | Recherche française, métadonnées Cinemeta/TMDb, saisons/épisodes, flux agrégés | Recherche, fiches, saisons, épisodes, flux |
| **Coflix** | Films / séries | FR | Séries et films | Recherche, saisons, lecteurs premium, domaines auto-réparés, Cloudflare/429, reprise | Recherche, fiches, épisodes, lecture, téléchargements, reprise |
| **AniList** | Sync (service) | Toutes | Suivi de visionnage | Token, mapping, reprise « Continue from AniList », progression | Reprise et mise à jour de la progression |
| **Match / YacineTV** | Sport en direct | Toutes | Football en direct | Grille d'événements, statuts (live/à venir/terminé), chaînes, HD/SD/Low/Auto, bitrate/GB/h, sonde de jouabilité, proxy local, mpv/VLC, Android | Match, choix de qualité, lecteurs, proxy, cache |
| **Local Downloads** | Bibliothèque locale | — | Fichiers téléchargés | Reprise, FDM, lecture, suppression, stockage | Navigateur de téléchargements, reprise |

> Note : le registre classe Papystreaming en `en` ; la recherche du site est française. C'est un point à vérifier côté source.

### 2.2 Fiches par source (particularités et limites)

**Anime-Sama** — La source la plus riche : anime, films animés, scans, VF/VOSTFR/multi-langues, planning de la semaine, suivi de séries et API de lecteurs signés. FreeFlix y ajoute la recherche, les saisons (nouveaux liens `<a>`), les épisodes, le planning, les suivis et la synchronisation AniList. Limites : dépend d'un site qui change souvent (domaines, format des saisons, lecteurs) ; les scans ne sont pas exploités dans le lecteur vidéo.

**French-Anime / French-Manga** — Spécialisé anime VF/VOSTFR, avec langues et épisodes. Complément français d'Anime-Sama. Limites : catalogue plus restreint, dépend du site.

**HiAnime** — Anime EN sub + dub, flux HLS directs, plusieurs serveurs, épisodes et sous-titres. Pratique pour le public anglophone. Limites : disponibilité par pays, qualité variable, sources qui cassent.

**GoldenAnime** — Agrège plusieurs extracteurs pour le VO + sous-titres, avec métadonnées AniList/IMDb. Richesse de secours quand un extracteur tombe. Limites : lenteur potentielle (sources séquentielles), qualité hétérogène.

**Nyaa** — Torrents anime haute qualité : recherche/filtres, seeders, tailles, qualités, lecture pendant le téléchargement (aria2 séquentiel + mpv). Pour les puristes et les connexions capricieuses. Limites : torrents, dépend de la disponibilité des pairs, pas de lecture instantanée.

**GoldenMS** — Films et séries avec métadonnées Cinemeta/Stremio, plusieurs sources et sous-titres. Bonne couverture anglophone. Limites : dépend de Cinemeta et des extracteurs tiers.

**YTS / EZTV** — Films EN récents en torrents (YTS) et séries via EZTV, avec qualités, tailles et seeders. Excellent pour les films récents en bonne qualité. Limites : torrents, anglais, catalogues limités aux nouveautés.

**French-Stream** — Séries et films français, recherche paginée, saisons, langues, lecteurs ; le site a durci son anti-bot (jeton `fsschal`, miroirs fs26). FreeFlix gère le backoff, les miroirs et la reprise. Limites : dépend du site et de Cloudflare.

**Papystreaming** — Films et séries, recherche française, métadonnées Cinemeta/TMDb, saisons/épisodes et flux agrégés. Limites : classement linguistique à vérifier, dépendance aux flux tiers.

**Coflix** — Séries et films français, recherche, saisons, lecteurs premium, domaines qui changent et auto-réparation. FreeFlix gère Cloudflare/429 et la reprise. Limites : le site change souvent, offre parfois bloquée.

**AniList** — Pas une source de flux : suivi de visionnage, mapping, reprise « Continue from AniList », mise à jour de progression. C'est la brique « cross-device » de FreeFlix. Limites : dépend du compte AniList et de la correspondance des titres.

**Match / YacineTV** — Football en direct : événements, statuts, chaînes, qualités HD/SD/Low/Auto, bitrate/GB/h, sonde de jouabilité, proxy local pour les en-têtes, mpv/VLC, Android. C'est le « sport » de FreeFlix. Limites : événements/liens fragiles, droits sportifs, qualité variable.

**Local Downloads** — Bibliothèque locale : fichiers, reprise, FDM, lecture, suppression, espace. C'est le « téléchargements » de FreeFlix, sans limite de plateforme.

### 2.3 Fonctionnalités transverses de FreeFlix

**Découverte**
- Accueil avec tableau de bord : reprise AniList, providers, Match, nouveautés, historique, téléchargements, statistiques, réglages.
- Recherche avec historique, filtres d'affichage, prévisualisation d'affiche dans la liste (selon terminal).
- Nouveautés personnalisées (selon l'historique/les suivis).
- Planning Anime-Sama (hebdomadaire, état de sortie, suivis).
- Historique, reprise, statistiques (total, jour/semaine/mois, série de jours, sources, genres, les plus regardés).
- Notifications quotidiennes des nouveaux épisodes (systemd/Windows Task Scheduler).

**Lecture**
- mpv, VLC, navigateur (selon flux), Android (lecteur externe) ; choix du lecteur ; badges de qualité/langue ; analyse des flux (résolution, bitrate, GB/h) ; sonde de jouabilité.
- Sous-titres externes (API Stremio/OpenSubtitles, IA, plusieurs langues) et clé OpenSubtitles ; épisode suivant ; reprise de position ; AniList.
- Proxy local pour les en-têtes/CDN, cache, Cloudflare/FlareSolverr, contournement de blocages.

**Téléchargements**
- Épisode ou saison entière, choix de qualité, yt-dlp/ffmpeg/aria2, reprise, parallélisme, annulation, barre de progression, FDM, ouvrir avec FDM, badges « téléchargé », navigateur local, stockage.

**Match**
- Football en direct, grille d'événements, statuts, chaînes, qualités, bitrate, sonde, proxy local, mpv/VLC, Android, cache d'événements.

**Personnalisation / accessibilité**
- 12 thèmes (Noir, Default, Catppuccin, Dracula, Nord, Gruvbox, Tokyo Night, Rosé Pine, Everforest, Kanagawa, Solarized, Mono), icônes emoji/Nerd (avec fallback fontconfig), affiches sixel/chafa, animations/réduction du mouvement, interface FR/EN, souris/clavier, breadcrumbs, « un Back = un niveau ».
- Grands principes d'ergonomie : menus inline, aperçu d'affiche, historique de recherche, aide contextuelle, badges (✓ vu, ▸ reprendre, ⬇ téléchargé), chargement/spinners, toasts.

**Technique / distribution**
- Multi-sources avec registre et filtrage par langue ; scraping résilient (miroirs, cache, sélecteurs et portails hot-patchés) ; proxy/cache ; Cloudflare/FlareSolverr.
- Cross-platform : Linux, macOS, Windows, Android/Termux ; application WezTerm optionnelle (3.x) ; moteur mis à jour seul ; paquets natifs ; installation `uv`/`pip` ; auto-update vérifiée SHA-256 ; données conservées.
- Thème « app » : fenêtre WezTerm, icône de menu, affiches nettes, icônes Nerd ; terminal reste le défaut.
- Respect de la vie privée : pas de compte obligatoire, pas de pub, données locales (hors AniList/OpenSubtitles optionnels).

### 2.4 UX/design actuel de FreeFlix

- **Modèle** : TUI (terminal) + app fenêtre optionnelle (WezTerm) ; navigation clavier avant tout, souris supportée ; menus inline et plein écran ; fil d'Ariane ; un seul niveau de retour.
- **Accueil** : dashboard avec sections (reprise AniList, nouveautés, planning, etc.), menu providers classés (anime puis films/séries), Match, historique, téléchargements, stats, réglages.
- **Recherche** : saisie, historique, résultats avec aperçu d'affiche (sixel/chafa) et métadonnées, filtrage par frappe.
- **Fiches** : affiche, titre, genres, langues, saisons, épisodes, lecteurs, qualités, téléchargements, reprise.
- **Choix** : menus de langues, saisons, épisodes, lecteurs, qualités, sous-titres, avec badges.
- **Lecture** : lecteur externe (mpv/VLC/navigateur/Android), pas de vidéo dans le terminal ; reprise/épisode suivant ; sous-titres.
- **Téléchargements** : barre de progression, annulation, parallélisme, reprise, bibliothèque locale.
- **Identité visuelle** : 12 thèmes, icônes Nerd/emoji, affiches sixel/chafa, animations discrètes, interface bilingue FR/EN.
- **Forces** : gratuit, sans pub, sans compte, rapide, léger, multi-sources, hors ligne, sport en direct, AniList, cross-platform, auto-update, hot-patch, confidentialité, communauté open-source.
- **Limites** : pas de profils multiples, pas de recommandations, pas de rails « Continuer »/« Ma liste » unifiés, pas de contrôle parental, pas d'accessibilité lecteur d'écran, métadonnées limitées, pas de social/watch party, pas de jeux, pas de TV live généraliste, pas de 4K/HDR garantis, pas de trailers, pas de « skip intro » automatique, pas de téléchargements intelligents, pas de synchronisation multi-appareils hors AniList, dépendance à des sources non officielles (fragilité, légalité).

### 2.5 Correspondance plateformes ↔ FreeFlix

| Fonctionnalité | Où c'est un standard | FreeFlix aujourd'hui | Opportunité |
|---|---|---|---|
| Profils multiples | Netflix, Disney+, Max, Apple TV | ❌ | P1 |
| Continuer à regarder (rail accueil) | Toutes | ⚠️ historique/reprise, pas de rail | P0 |
| Ma liste / watchlist unifiée | Toutes | ⚠️ suivis par source, pas unifiés | P0/P1 |
| Recommandations « parce que… » | Netflix, Prime, Disney+ | ❌ | P1 |
| Top 10 / tendances | Netflix, Disney+, Max | ❌ | P1 |
| Hubs par marque/genre | Disney+, Max, Prime | ⚠️ catégories de sources | P1 |
| Fiche détail riche (casting, année, note, synopsis) | Toutes | ⚠️ partiel | P0 |
| Reprise/épisode suivant/skip intro | Netflix, Disney+, Prime | ⚠️ reprise + « épisode suivant » manuel | P0/P1 |
| Téléchargements/hors ligne | Toutes | ✅ | P2 (smart downloads) |
| Qualité/4K/HDR/Atmos | Toutes | ⚠️ selon source, pas d'indicateurs | P1 (badges) |
| Sous-titres/audio | Toutes | ✅ sous-titres externes, pistes mpv | P1 (UI) |
| Contrôle parental/kids | Toutes | ❌ | P1 |
| Accessibilité | Toutes | ⚠️ réduction du mouvement | P1 |
| Sport en direct/EPG | Canal+, Prime, Max, Disney+ | ⚠️ Match football seulement | P1 (EPG/rappels) |
| X-Ray / métadonnées | Prime Video | ❌ | P1 |
| Social / watch party | Prime/Apple/Plex | ❌ | P2 |
| Jeux | Netflix, Crunchyroll, Prime | ❌ | hors sujet |
| TV live généraliste | Canal+, Molotov, Hulu | ❌ | P2 |
| Publicité | Netflix/Disney+/Prime/Max | ❌ (gratuit) | non |
| Bundles | Disney+, Canal+, Prime | ✅ agrégation de sources | force |
| Auto-update / app | Toutes | ✅ (3.x) | force |
| Curation éditoriale | ARTE, MUBI | ❌ | P2 |

---

## 3. Opportunités pour FreeFlix (priorisées)

### 3.1 P0 — gains rapides, forte perception produit

1. **Rail « Continuer à regarder »** sur l'accueil (à partir de `history`/reprise/AniList) avec progression, « Reprendre » et « Épisode suivant ».
2. **Rail « Ma liste »** : unifier les séries suivies (follows) et une watchlist manuelle multi-sources ; ajouter un bouton « + Ma liste » sur les fiches.
3. **Fiche détail « plateforme »** : héros/affiche, titre, année, genres, note, source, synopsis, distribution (si disponible), actions Lire/Reprendre, Télécharger, Suivre, Sélectionner la saison ; épisodes avec badges.
4. **« Passer l'intro » / enchaînement automatique** : détection simple (durée) ou bouton ; « Épisode suivant » avec compte à rebours.
5. **Recherche unifiée et filtres** : chercher dans tous les providers, filtrer par type (film/série/anime), genre, année, langue, source ; trier par pertinence/popularité.
6. **« X-Ray » FreeFlix** : fiche metadata enrichie (année, genres, note, durée, source, qualité du flux, bitrate, sous-titres disponibles, nombre de saisons/épisodes).

### 3.2 P1 — vraie différenciation produit

7. **Profils multiples** (foyer) : progression, historique, suivis, listes, préférences par profil ; sélection au lancement ; PIN.
8. **Contrôle parental / mode enfant** : limites d'âge, filtrage des sources/providers, masquage des contenus sensibles, PIN, session enfant.
9. **Recommandations locales** : « Parce que vous avez regardé… » à partir de l'historique, des genres, AniList ; « Top 10 » par source/global ; tendances.
10. **Hubs par univers** : Anime FR, Anime VO, Films, Séries, Sport, Planning, Nouveautés, « Choix de la rédaction ».
11. **Accessibilité** : modes haut contraste, taille de police, libellés lecteur d'écran, audio-description/sous-titres, réduction de mouvement (déjà), raccourcis clavier documentés.
12. **Sport/EPG** : grille hebdomadaire, rappels, scores, « en direct maintenant », favoris d'équipes ; au-delà du football.
13. **Téléchargements intelligents** : télécharger automatiquement les N prochains épisodes, gérer le stockage, qualité par défaut, reprise multi-appareils (via AniList/fichier de sync).
14. **Sous-titres/audio** : sélection de piste, langue par défaut, style, synchronisation, téléchargement automatique.
15. **Trailers/bandes-annonces** : via TMDb/YouTube (si disponible) dans la fiche.

### 3.3 P2 — plus tard / selon la vision

16. **Watch party / social** : salons de visionnage, partage de liste, commentaires (complexe en terminal).
17. **TV live généraliste** : chaînes, EPG, replay (nécessite des sources et un cadre légal).
18. **Curation éditoriale** : collections « Choix de la rédaction », thèmes mensuels, dossiers.
19. **Synchronisation cloud** : profils/listes/reprise sur plusieurs appareils (au-delà d'AniList).
20. **Statistiques enrichies** : temps de visionnage, genres, sources, streak, objectifs, graphiques.

### 3.4 Ce que FreeFlix ne doit pas copier

- **Publicité** : c'est sa promesse « gratuit, sans pub ».
- **Complexité de Prime Video** : FreeFlix doit rester lisible et rapide.
- **Prix/qualité artificiels** : pas de paliers 4K ; la qualité dépend des sources.
- **Jeux/vidéo verticale** : hors du cœur terminal.
- **Bundle/verrouillage** : FreeFlix est l'agrégateur, pas le silo.

### 3.5 Synthèse stratégique

FreeFlix n'est pas une plateforme de plus : c'est **l'agrégateur local, gratuit et sans pub** de sources que les plateformes n'offrent pas ensemble. Sa force est la couverture multi-sources + le téléchargement + le sport + AniList + la légèreté. Pour que ça « marche partout » et séduise, il faut investir dans **le produit** : accueil en rails, fiches riches, profils, recommandations, reprise/épisode suivant, parental, accessibilité, et une fiabilité sans faille des sources. C'est exactement ce que les grandes plateformes ont réussi à imposer comme standard d'expérience.

---

## 4. Sources

- Netflix — Plans and Pricing (aide officielle) : <https://help.netflix.com/en/node/24926>
- PCMag — Netflix Review (mai 2026) : <https://www.pcmag.com/reviews/netflix>
- MeFmobile — Netflix Plans 2026 (prix/écrans/4K/téléchargements) : <https://mefmobile.org/netflix-subscription-plans-explained-ads-screens-resolution-and-downloads-2026/>
- Yahoo Tech — Best Video Streaming Services 2026 : <https://tech.yahoo.com/streaming/articles/best-video-streaming-services-2026-213104140.html>
- BULB — Netflix Games / live / stratégie 2026 : <https://www.bulbapp.io/p/028ca5ae-b4bd-4a67-9ee7-9159b072703f/the-netflix-monopoly-why-streaming-is-no-longer-enough>
- Disney+ (États-Unis) — offres, Hulu/ESPN, parental : <https://www.disneyplus.com/>
- Disney+ (Espagne) — plans et prix : <https://www.disneyplus.com/en-es>
- Disney Australia — Standard with Ads (avril 2026) : <https://www.disney.com.au/new-disney-plus-ad-supported-plan-now-available-in-australia-and-new-zealand>
- Amazon Prime Video — guide des fonctionnalités (2026) : <https://createprimevideo.amazon/uk_uk/breakingNews/03-01-2026-What%20Is%20Prime%20VideoUK>
- Max — B/R Sports et paliers : <https://www.max.com/sports/nhl>
- Apple App Store — Max tiers (With Ads / Ad-Free / Ultimate) : <https://apps.apple.com/ua/mac/story/id1683668374?l=uk>
- Apple TV — page officielle : <https://www.apple.com/apple-tv/>
- PCMag — Apple TV Review (2026) : <https://uk.pcmag.com/video-streaming-services/123361/apple-tv>
- Crunchyroll — annonce prix/avantages 2026 : <https://www.crunchyroll.com/de/news/announcements/2026/2/2/crunchyroll-premium-neue-abo-preise>
- MeFmobile — Crunchyroll Free vs Premium 2026 : <https://mefmobile.org/crunchyroll-free-vs-premium-detailed-comparison-2026/>
- Canal+ — fonctionnalités (aide, Pologne) : <https://pl.canalplus.com/pomoc/jakie-funkcjonalnosci>
- Canal+ — Tout Canal+ (Tchad, 300+ chaînes, options 2/4 écrans) : <https://subscribe.canalplus.com/td/produits/tcadd/tout-canal/1>
- ARTE TV — App Store (direct, replay, catégories, ARTE Concert) : <https://apps.apple.com/bf/app/arte-tv-direct-replay-et/id405028510?l=fr-FR&platform=tv>
- YouTube Premium — avantages (support Google) : <https://support.google.com/youtube/answer/6308116>
- Paramount+ — page officielle : <https://www.paramountplus.com/>
- Business Insider — Paramount+ plans 2026 : <https://www.businessinsider.com/guides/streaming/paramount-plus-streaming-service-app>
- Peacock — page officielle : <https://www.peacocktv.com>
- Hulu + Live TV — Disney+ : <https://www.disneyplus.com/welcome/hulu-live-tv>
- CNET — Best Free TV Streaming Services 2026 (Tubi, Pluto, etc.) : <https://www.cnet.com/tech/services-and-software/best-free-tv-streaming-services/>
- ADN — À propos de l'offre : <https://support.animationdigitalnetwork.com/hc/fr/articles/32424039880861-%C3%80-propos-de-l-offre-ADN>
- Molotov — Extended (130+ chaînes, cloud, 4 écrans) : <https://aide.molotov.tv/hc/fr/articles/7744754257041-Molotov-Extended>
- Showmax — page officielle Afrique : <https://www.showmax.com/>
- PCMag — HBO Max / comparatif (prix, 4K, pub) : <https://au.pcmag.com/video-streaming-services/37278/the-best-video-streaming-services>
- Références internes FreeFlix : `README.md`, `src/freeflix_cli/` (registre des providers, handlers, scraping, playback, terminal_image, themes, main), version 3.1.1.
