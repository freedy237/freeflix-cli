(() => {
  'use strict';

  const root = document.documentElement;
  const $ = (sel, scope = document) => scope.querySelector(sel);
  const $$ = (sel, scope = document) => Array.from(scope.querySelectorAll(sel));
  const reduceMotion = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const finePointer = window.matchMedia && window.matchMedia('(hover: hover) and (pointer: fine)').matches;
  let currentLang = root.lang === 'en' ? 'en' : 'fr';
  let menuOpen = false;
  let paused = root.classList.contains('motion-paused');
  let starTotal = null;
  let activePlatform = 'windows';
  let activeShowreel = 'app';
  let lightboxKey = '';
  let copyTimer = null;

  const fr = {
    'meta.title': 'FreeFlix — Tout l’écran. Sans billet.',
    'meta.description': 'FreeFlix : films, séries, animes et matchs en direct. Application desktop/mobile et terminal, gratuite, sans compte, sans publicité, sans abonnement.',
    'skip': 'Aller au contenu',
    'nav.aria': 'Navigation',
    'nav.mobile_aria': 'Navigation mobile',
    'nav.experience': 'L’expérience',
    'nav.features': 'Fonctionnalités',
    'nav.showcase': 'En mouvement',
    'nav.download': 'Télécharger',
    'nav.community': 'Communauté',
    'nav.faq': 'FAQ',
    'nav.download_cta': 'Installer',
    'nav.star_aria': 'Mettre une étoile à FreeFlix sur GitHub',
    'nav.lang_aria': 'Changer de langue',
    'nav.menu_open': 'Ouvrir le menu',
    'nav.menu_close': 'Fermer le menu',
    'theme.to_light': 'Activer le thème clair',
    'theme.to_dark': 'Activer le thème sombre',
    'hero.kicker': 'Films · Séries · Animes · Matchs',
    'hero.title': 'Tout l’écran.<br><em>Sans billet.</em>',
    'hero.sub': 'FreeFlix réunit films, séries, animes et matchs en direct dans une seule expérience. Deux clients, une mémoire, zéro compte.',
    'hero.download': 'Installer FreeFlix',
    'hero.download_for': 'Installer sur ',
    'hero.demos': 'Voir les démos',
    'hero.stars_label': 'sur GitHub',
    'hero.license': 'GPLv3',
    'hero.free': 'Sans pub · sans compte',
    'hero.platforms': 'Windows · macOS · Linux · Android · iPhone · Terminal',
    'hero.scroll': 'Découvrir',
    'hero.ring_aria': 'Sélection d’affiches FreeFlix en rotation',
    'hero.pause': 'Pause',
    'hero.pause_aria': 'Mettre le mouvement en pause',
    'hero.play': 'Lecture',
    'hero.play_aria': 'Reprendre le mouvement',
    'marquee.1': 'Sans compte', 'marquee.2': 'Sans pub', 'marquee.3': 'Sans abonnement',
    'marquee.4': '10 sources CLI', 'marquee.5': 'GPLv3', 'marquee.6': 'Fait pour regarder',
    'experience.kicker': 'L’expérience',
    'experience.title': 'Un seul endroit.<br><em>Tous tes écrans.</em>',
    'experience.sub': 'Le même film, la même série, le même anime — sur ton ordinateur, ton téléphone et dans ton terminal.',
    'experience.alt': 'Accueil de l’application FreeFlix',
    'experience.phone_alt': 'FreeFlix sur téléphone',
    'experience.chip1': 'Reprendre',
    'experience.chip2': 'VF · VOSTFR',
    'experience.stat': 'clients, une seule mémoire',
    'experience.p1.title': 'Un lecteur qui ne lâche pas.',
    'experience.p1.text': 'Qualités, sous-titres, reprise, épisode suivant. Quand une source tombe, FreeFlix cherche ailleurs.',
    'experience.p2.title': 'Une mémoire, deux clients.',
    'experience.p2.text': 'L’application et le terminal partagent l’historique, la reprise, les réglages et les téléchargements.',
    'experience.p3.title': 'Des fiches qui donnent envie.',
    'experience.p3.text': 'Synopsis, genres, casting, saisons, langues : tout est là avant de lancer la lecture.',
    'experience.cta': 'Explorer les fonctionnalités',
    'features.kicker': 'Tout y est',
    'features.title': 'Tout ce qu’il faut,<br><em>rien de plus.</em>',
    'features.sub': 'Fiches complètes, direct, téléchargements, AniList et mises à jour intégrées. L’essentiel est là, sans gadget.',
    'bento.catalog.tag': 'Catalogue',
    'bento.catalog.title': 'Trouver, puis regarder.',
    'bento.catalog.text': 'Recherche multi-sources, filtres, affiches. Un menu rapide, une fiche complète, puis la lecture.',
    'bento.download.tag': 'Téléchargements',
    'bento.download.title': 'Emporter ses films.',
    'bento.download.text': 'Saisons entières, reprise après coupure, fichiers rangés. Le hors-ligne qui tient ses promesses.',
    'screens.aria': 'Pages de l’application',
    'screens.home.title': 'Accueil',
    'screens.home.text': 'L’affiche du moment, puis tes reprises.',
    'screens.detail.title': 'Fiche',
    'screens.detail.text': 'Synopsis, note, langues et lecture, au même endroit.',
    'screens.search.title': 'Recherche',
    'screens.search.text': 'Tape un titre : les résultats arrivent pendant que tu écris.',
    'screens.schedule.title': 'Programme',
    'screens.schedule.text': 'Les animes de la semaine, jour par jour.',
    'screens.sport.title': 'Sport',
    'screens.sport.text': 'Les matchs à venir, avec l’heure et la chaîne.',
    'bento.live.tag': 'Direct',
    'bento.live.title': 'Le direct, sans attendre.',
    'bento.live.text': 'Matchs en direct, TV du monde, chaînes favorites. La qualité est mesurée sur l’image réelle.',
    'bento.live.row1': 'Football',
    'bento.live.row2': 'Tennis',
    'bento.live.row3': 'Info en continu',
    'bento.schedule.tag': 'Programme',
    'bento.schedule.title': 'Le programme, jour par jour.',
    'bento.schedule.text': 'Animes de la semaine et matchs à venir, servis au bon moment.',
    'bento.schedule.alt': 'Programme des animes et matchs',
    'bento.mobile.tag': 'Partout',
    'bento.mobile.title': 'Sur tous les écrans.',
    'bento.mobile.text': 'Windows, macOS, Linux, Android, iPhone. Et Cast vers ta télé.',
    'bento.open.tag': 'Open source',
    'bento.open.title': 'Ouvert, par construction.',
    'bento.open.text': 'Code GPLv3, zéro télémétrie. Un projet qui se répare et s’améliore avec sa communauté.',
    'bento.open.stars_label': 'étoiles sur GitHub',
    'bento.open.cta': 'Voir le code',
    'showcase.kicker': 'En mouvement',
    'showcase.title': 'Regarde-le<br><em>bouger.</em>',
    'showcase.sub': 'Deux démos. Un seul écosystème : l’application et le terminal.',
    'showcase.tab.app': 'Application',
    'showcase.tab.cli': 'Terminal',
    'showcase.tabs_aria': 'Choisir une démo',
    'showcase.video_aria': 'Démo de FreeFlix',
    'showcase.app.caption': 'L’application : accueil, recherche, programme, téléchargements.',
    'showcase.cli.caption': 'Le terminal : 10 sources, TUI, mpv, Anime4K.',
    'gallery.zoom': 'Agrandir l’image',
    'gallery.close': 'Fermer',
    'download.kicker': 'Prêt à regarder ?',
    'download.title': 'Télécharge.<br><em>Regarde.</em>',
    'download.sub': 'Choisis ta plateforme. Aucun compte, aucun paiement.',
    'download.version_label': 'Version',
    'download.all': 'Toutes les versions',
    'download.platforms_aria': 'Plateformes',
    'platform.windows.kicker': 'Windows · x64',
    'platform.windows.title': 'Windows',
    'platform.windows.text': 'L’application complète, pour regarder sur ton PC.',
    'platform.windows.primary': 'Installer Windows',
    'platform.windows.secondary': 'Windows 11 ARM64',
    'platform.windows.note': 'Installateur non signé : SmartScreen peut demander une confirmation.',
    'platform.windows.alt': 'FreeFlix sur ordinateur',
    'platform.macos.kicker': 'macOS · Apple Silicon',
    'platform.macos.title': 'macOS',
    'platform.macos.text': 'Le même lecteur, taillé pour ton Mac.',
    'platform.macos.primary': 'Télécharger le DMG',
    'platform.macos.note': 'Non signé : Gatekeeper peut demander une confirmation.',
    'platform.macos.alt': 'FreeFlix sur Mac',
    'platform.linux.kicker': 'Linux · Debian / Ubuntu / Fedora',
    'platform.linux.title': 'Linux',
    'platform.linux.text': 'Au choix : le paquet de ta distribution, ou le terminal.',
    'platform.linux.primary': '.deb amd64',
    'platform.linux.secondary': '.rpm x86_64',
    'platform.linux.arm': 'Linux ARM64',
    'platform.linux.note': 'Le RPM dépend de gtk3, mpv-libs, ffmpeg et yt-dlp (RPM Fusion).',
    'platform.linux.alt': 'FreeFlix sur Linux',
    'platform.android.kicker': 'Android · 7 ou plus récent',
    'platform.android.title': 'Android',
    'platform.android.text': 'Le catalogue dans ta poche, sur téléphone et Android TV.',
    'platform.android.primary': 'Télécharger l’APK',
    'platform.android.note': 'APK signé. L’application se met à jour depuis l’accueil.',
    'platform.android.alt': 'FreeFlix sur Android',
    'platform.ios.kicker': 'iPhone · iPad · iOS 15 ou plus récent',
    'platform.ios.title': 'iPhone / iPad',
    'platform.ios.text': 'FreeFlix sur iPhone, avec les mises à jour à la main.',
    'platform.ios.primary': 'Télécharger l’IPA',
    'platform.ios.guide': 'Guide d’installation',
    'platform.ios.note': 'Apple ID gratuit : l’app expire après 7 jours. Re-signez-la avec iloader avant expiration.',
    'platform.ios.alt': 'FreeFlix sur iPhone',
    'platform.terminal.kicker': 'Terminal · Python 3.9+',
    'platform.terminal.title': 'FreeFlix CLI',
    'platform.terminal.text': 'Le client historique : 10 sources, torrents, Live TV, Anime4K.',
    'platform.terminal.copy': 'Copier la commande',
    'platform.terminal.copy_label': 'Copier',
    'platform.terminal.copied': 'Copié !',
    'platform.terminal.pypi': 'Voir sur PyPI',
    'platform.terminal.note': 'Une seule commande. Puis lance <code>freeflix</code>.',
    'platform.terminal.alt': 'Interface terminal FreeFlix',
    'support.kicker': 'Communauté',
    'support.title': 'Un projet.<br><em>Une communauté.</em>',
    'support.sub': 'FreeFlix est ouvert, gratuit, et le restera. Aide-le à grandir.',
    'support.stars.label': 'étoiles sur GitHub',
    'support.stars.text': 'Une étoile rend le projet plus visible pour celles et ceux qui cherchent une alternative libre.',
    'support.stars.button': 'Mettre une étoile',
    'support.whatsapp.title': 'Le groupe WhatsApp',
    'support.whatsapp.text': 'Retours, entraide, annonces de versions. Rejoins la conversation.',
    'support.whatsapp.button': 'Rejoindre',
    'support.donate.title': 'Faire un don',
    'support.donate.text': 'FreeFlix n’a pas de paywall. Pour soutenir le projet, contacte l’administrateur du groupe WhatsApp.',
    'support.donate.button': 'Contacter l’admin',
    'support.donate.note': 'Aucun paiement n’est demandé sur ce site.',
    'faq.kicker': 'Questions',
    'faq.title': 'Tout ce qu’il faut savoir.',
    'faq.sub': 'FreeFlix est un projet indépendant. Voici les réponses aux questions qu’on nous pose le plus.',
    'faq.q1': 'FreeFlix est-il vraiment gratuit ?',
    'faq.a1': 'Oui. Pas de compte, pas de publicité, pas d’abonnement. Les dons restent facultatifs, via l’administrateur du groupe WhatsApp.',
    'faq.q2': 'D’où viennent les films et séries ?',
    'faq.a2': 'FreeFlix cherche des liens publics sur des sites tiers indépendants et n’héberge aucun média. L’utilisateur reste responsable du respect des lois de son pays.',
    'faq.q3': 'Pourquoi l’app iPhone expire-t-elle après 7 jours ?',
    'faq.a3': 'Avec un Apple ID gratuit, le certificat de développement dure 7 jours. L’app doit être re-signée avec iloader avant expiration. Le <a href="FreeFlix-iPhone-Install-Guide.pdf">guide PDF</a> détaille la procédure.',
    'faq.q4': 'Pourquoi Windows ou macOS demandent-ils une confirmation ?',
    'faq.a4': 'Les installateurs ne sont pas signés. SmartScreen et Gatekeeper demandent une confirmation. Le code reste ouvert et vérifiable sur GitHub.',
    'faq.q5': 'Quels sont les deux clients ?',
    'faq.a5': '<strong>FreeFlix CLI App</strong> est l’application desktop/mobile. <strong>FreeFlix CLI</strong> est le client terminal, avec les mêmes sources et la même mémoire.',
    'faq.q6': 'Puis-je contribuer ?',
    'faq.a6': 'Oui. Ouvre une issue ou une pull request sur GitHub, mets une étoile au projet, ou rejoins le groupe WhatsApp pour en parler.',
    'footer.tagline': 'Films, séries, animes et matchs. Gratuit, ouvert, sans compte.',
    'footer.releases': 'Versions',
    'footer.license': 'Licence',
    'footer.disclaimer': '<strong>FreeFlix n’héberge aucun média.</strong> Il affiche des liens et des métadonnées provenant de sites tiers indépendants. L’utilisateur reste responsable du respect des lois de son pays.',
    'footer.rights': 'FreeFlix · 2026',
    'footer.made': 'GPLv3 · Fait avec soin.',
    'footer.top': 'Retour en haut',
    'backtotop': 'Revenir en haut'
  };

  const en = {
    'meta.title': 'FreeFlix — Every screen. No ticket.',
    'meta.description': 'FreeFlix: movies, series, anime and live matches. Desktop/mobile app and terminal, free, no account, no ads, no subscription.',
    'skip': 'Skip to content',
    'nav.aria': 'Navigation',
    'nav.mobile_aria': 'Mobile navigation',
    'nav.experience': 'The experience',
    'nav.features': 'Features',
    'nav.showcase': 'In motion',
    'nav.download': 'Download',
    'nav.community': 'Community',
    'nav.faq': 'FAQ',
    'nav.download_cta': 'Install',
    'nav.star_aria': 'Star FreeFlix on GitHub',
    'nav.lang_aria': 'Switch language',
    'nav.menu_open': 'Open menu',
    'nav.menu_close': 'Close menu',
    'theme.to_light': 'Switch to light theme',
    'theme.to_dark': 'Switch to dark theme',
    'hero.kicker': 'Films · Series · Anime · Matches',
    'hero.title': 'Every screen.<br><em>No ticket.</em>',
    'hero.sub': 'FreeFlix brings movies, series, anime and live matches into one experience. Two clients, one memory, zero account.',
    'hero.download': 'Install FreeFlix',
    'hero.download_for': 'Install on ',
    'hero.demos': 'Watch the demos',
    'hero.stars_label': 'on GitHub',
    'hero.license': 'GPLv3',
    'hero.free': 'No ads · no account',
    'hero.platforms': 'Windows · macOS · Linux · Android · iPhone · Terminal',
    'hero.scroll': 'Discover',
    'hero.ring_aria': 'A rotating selection of FreeFlix posters',
    'hero.pause': 'Pause',
    'hero.pause_aria': 'Pause motion',
    'hero.play': 'Play',
    'hero.play_aria': 'Resume motion',
    'marquee.1': 'No account', 'marquee.2': 'No ads', 'marquee.3': 'No subscription',
    'marquee.4': '10 sources CLI', 'marquee.5': 'GPLv3', 'marquee.6': 'Made for watching',
    'experience.kicker': 'The experience',
    'experience.title': 'One place.<br><em>Every screen.</em>',
    'experience.sub': 'The same movie, series or anime — on your computer, your phone and in your terminal.',
    'experience.alt': 'FreeFlix app home',
    'experience.phone_alt': 'FreeFlix on a phone',
    'experience.chip1': 'Resume',
    'experience.chip2': 'VF · VOSTFR',
    'experience.stat': 'clients, one memory',
    'experience.p1.title': 'A player that does not give up.',
    'experience.p1.text': 'Qualities, subtitles, resume, next episode. When a source fails, FreeFlix looks elsewhere.',
    'experience.p2.title': 'One memory, two clients.',
    'experience.p2.text': 'The app and the terminal share history, playback position, settings and downloads.',
    'experience.p3.title': 'Pages that make you want to watch.',
    'experience.p3.text': 'Synopsis, genres, cast, seasons, languages: everything is there before you press play.',
    'experience.cta': 'Explore features',
    'features.kicker': 'Everything is here',
    'features.title': 'Everything you need,<br><em>nothing more.</em>',
    'features.sub': 'Complete pages, live TV, downloads, AniList and built-in updates. The essentials are here, no gimmicks.',
    'bento.catalog.tag': 'Catalogue',
    'bento.catalog.title': 'Find it, then watch.',
    'bento.catalog.text': 'Multi-source search, filters, posters. A quick menu, a complete page, then playback.',
    'bento.download.tag': 'Downloads',
    'bento.download.title': 'Take them with you.',
    'bento.download.text': 'Whole seasons, resume after a cut, tidy files. Offline that keeps its promises.',
    'screens.aria': 'Pages of the application',
    'screens.home.title': 'Home',
    'screens.home.text': 'The poster of the day, then what you left off.',
    'screens.detail.title': 'Title page',
    'screens.detail.text': 'Synopsis, rating, languages and playback, in one place.',
    'screens.search.title': 'Search',
    'screens.search.text': 'Type a title: results come while you write.',
    'screens.schedule.title': 'Schedule',
    'screens.schedule.text': 'The anime of the week, day by day.',
    'screens.sport.title': 'Sport',
    'screens.sport.text': 'Upcoming matches, with the time and the channel.',
    'bento.live.tag': 'Live',
    'bento.live.title': 'Live, without waiting.',
    'bento.live.text': 'Live matches, TV from around the world, favourite channels. Quality is measured on the actual picture.',
    'bento.live.row1': 'Football',
    'bento.live.row2': 'Tennis',
    'bento.live.row3': 'Rolling news',
    'bento.schedule.tag': 'Schedule',
    'bento.schedule.title': 'The schedule, day by day.',
    'bento.schedule.text': 'Anime of the week and upcoming matches, right on time.',
    'bento.schedule.alt': 'Anime and matches schedule',
    'bento.mobile.tag': 'Everywhere',
    'bento.mobile.title': 'On every screen.',
    'bento.mobile.text': 'Windows, macOS, Linux, Android, iPhone. And Cast to your TV.',
    'bento.open.tag': 'Open source',
    'bento.open.title': 'Open by design.',
    'bento.open.text': 'GPLv3 source code, zero telemetry. A project that gets fixed and improved with its community.',
    'bento.open.stars_label': 'stars on GitHub',
    'bento.open.cta': 'View the code',
    'showcase.kicker': 'In motion',
    'showcase.title': 'Watch it<br><em>move.</em>',
    'showcase.sub': 'Two demos. One ecosystem: the app and the terminal.',
    'showcase.tab.app': 'App',
    'showcase.tab.cli': 'Terminal',
    'showcase.tabs_aria': 'Choose a demo',
    'showcase.video_aria': 'FreeFlix demo',
    'showcase.app.caption': 'The app: home, search, schedule, downloads.',
    'showcase.cli.caption': 'The terminal: 10 sources, TUI, mpv, Anime4K.',
    'gallery.zoom': 'Enlarge image',
    'gallery.close': 'Close',
    'download.kicker': 'Ready to watch?',
    'download.title': 'Download.<br><em>Watch.</em>',
    'download.sub': 'Choose your platform. No account, no payment.',
    'download.version_label': 'Version',
    'download.all': 'All releases',
    'download.platforms_aria': 'Platforms',
    'platform.windows.kicker': 'Windows · x64',
    'platform.windows.title': 'Windows',
    'platform.windows.text': 'The full app, to watch on your PC.',
    'platform.windows.primary': 'Install Windows',
    'platform.windows.secondary': 'Windows 11 ARM64',
    'platform.windows.note': 'Unsigned installer: SmartScreen may ask for confirmation.',
    'platform.windows.alt': 'FreeFlix on desktop',
    'platform.macos.kicker': 'macOS · Apple Silicon',
    'platform.macos.title': 'macOS',
    'platform.macos.text': 'The same player, made for your Mac.',
    'platform.macos.primary': 'Download DMG',
    'platform.macos.note': 'Unsigned: Gatekeeper may ask for confirmation.',
    'platform.macos.alt': 'FreeFlix on Mac',
    'platform.linux.kicker': 'Linux · Debian / Ubuntu / Fedora',
    'platform.linux.title': 'Linux',
    'platform.linux.text': 'Your choice: your distribution’s package, or the terminal.',
    'platform.linux.primary': '.deb amd64',
    'platform.linux.secondary': '.rpm x86_64',
    'platform.linux.arm': 'Linux ARM64',
    'platform.linux.note': 'The RPM package depends on gtk3, mpv-libs, ffmpeg and yt-dlp (RPM Fusion).',
    'platform.linux.alt': 'FreeFlix on Linux',
    'platform.android.kicker': 'Android · 7 or newer',
    'platform.android.title': 'Android',
    'platform.android.text': 'The catalogue in your pocket, on phone and Android TV.',
    'platform.android.primary': 'Download APK',
    'platform.android.note': 'Signed APK. The app updates itself from the home screen.',
    'platform.android.alt': 'FreeFlix on Android',
    'platform.ios.kicker': 'iPhone · iPad · iOS 15 or newer',
    'platform.ios.title': 'iPhone / iPad',
    'platform.ios.text': 'FreeFlix on iPhone, with manual re-signing for updates.',
    'platform.ios.primary': 'Download IPA',
    'platform.ios.guide': 'Installation guide',
    'platform.ios.note': 'Free Apple ID: the app expires after 7 days. Re-sign it with iloader before expiry.',
    'platform.ios.alt': 'FreeFlix on iPhone',
    'platform.terminal.kicker': 'Terminal · Python 3.9+',
    'platform.terminal.title': 'FreeFlix CLI',
    'platform.terminal.text': 'The historic client: 10 sources, torrents, Live TV, Anime4K.',
    'platform.terminal.copy': 'Copy command',
    'platform.terminal.copy_label': 'Copy',
    'platform.terminal.copied': 'Copied!',
    'platform.terminal.pypi': 'View on PyPI',
    'platform.terminal.note': 'One command. Then run <code>freeflix</code>.',
    'platform.terminal.alt': 'FreeFlix terminal interface',
    'support.kicker': 'Community',
    'support.title': 'A project.<br><em>A community.</em>',
    'support.sub': 'FreeFlix is open, free, and will stay that way. Help it grow.',
    'support.stars.label': 'stars on GitHub',
    'support.stars.text': 'A star makes the project more visible to people looking for a free alternative.',
    'support.stars.button': 'Star the project',
    'support.whatsapp.title': 'The WhatsApp group',
    'support.whatsapp.text': 'Feedback, help and release announcements. Join the conversation.',
    'support.whatsapp.button': 'Join',
    'support.donate.title': 'Donate',
    'support.donate.text': 'FreeFlix has no paywall. To support the project, contact the WhatsApp group admin.',
    'support.donate.button': 'Contact the admin',
    'support.donate.note': 'No payment is requested on this site.',
    'faq.kicker': 'Questions',
    'faq.title': 'Everything you need to know.',
    'faq.sub': 'FreeFlix is an independent project. Here are answers to the questions we hear most.',
    'faq.q1': 'Is FreeFlix really free?',
    'faq.a1': 'Yes. No account, no advertising, no subscription. Donations remain optional, via the WhatsApp group admin.',
    'faq.q2': 'Where do the movies and series come from?',
    'faq.a2': 'FreeFlix searches public links on independent third-party sites and hosts no media. You remain responsible for complying with the laws of your country.',
    'faq.q3': 'Why does the iPhone app expire after 7 days?',
    'faq.a3': 'With a free Apple ID, the development certificate lasts 7 days. The app must be re-signed with iloader before expiry. The <a href="FreeFlix-iPhone-Install-Guide.pdf">PDF guide</a> explains the procedure.',
    'faq.q4': 'Why do Windows or macOS ask for confirmation?',
    'faq.a4': 'The installers are not signed. SmartScreen and Gatekeeper ask for confirmation. The code remains open and verifiable on GitHub.',
    'faq.q5': 'What are the two clients?',
    'faq.a5': '<strong>FreeFlix CLI App</strong> is the desktop/mobile app. <strong>FreeFlix CLI</strong> is the terminal client, with the same sources and the same memory.',
    'faq.q6': 'Can I contribute?',
    'faq.a6': 'Yes. Open an issue or a pull request on GitHub, star the project, or join the WhatsApp group to talk about it.',
    'footer.tagline': 'Movies, series, anime and matches. Free, open, no account.',
    'footer.releases': 'Releases',
    'footer.license': 'License',
    'footer.disclaimer': '<strong>FreeFlix hosts no media.</strong> It displays links and metadata from independent third-party sites. You remain responsible for complying with the laws of your country.',
    'footer.rights': 'FreeFlix · 2026',
    'footer.made': 'GPLv3 · Made with care.',
    'footer.top': 'Back to top',
    'backtotop': 'Back to top'
  };

  const dict = { fr, en };
  const t = (key) => (dict[currentLang] && dict[currentLang][key]) || fr[key] || key;

  function persist(key, value) {
    try { localStorage.setItem(key, value); } catch (e) {}
    try {
      const url = new URL(location.href);
      const param = key === 'ff-lang' ? 'lang' : 'theme';
      if (value === 'fr' || value === 'dark') url.searchParams.delete(param);
      else url.searchParams.set(param, value);
      history.replaceState(null, '', url);
    } catch (e) {}
  }

  function updateThemeLabel() {
    const btn = $('#theme-toggle');
    if (!btn) return;
    const dark = root.dataset.theme !== 'light';
    btn.setAttribute('aria-label', t(dark ? 'theme.to_light' : 'theme.to_dark'));
  }

  function updateMotionLabel() {
    const label = $('#motion-label');
    const btn = $('#motion-toggle');
    if (label) label.textContent = t(paused ? 'hero.play' : 'hero.pause');
    if (btn) btn.setAttribute('aria-label', t(paused ? 'hero.play_aria' : 'hero.pause_aria'));
  }

  function updateMenuLabel() {
    const btn = $('#menu-toggle');
    if (btn) btn.setAttribute('aria-label', t(menuOpen ? 'nav.menu_close' : 'nav.menu_open'));
  }

  function formatStars(value, compact) {
    try {
      return new Intl.NumberFormat(currentLang, compact ? { notation: 'compact', maximumFractionDigits: 1 } : { maximumFractionDigits: 0 }).format(value);
    } catch (e) { return String(value); }
  }

  function renderStars() {
    if (starTotal === null) return;
    $$('[data-star-count]').forEach((el) => {
      el.textContent = formatStars(starTotal, el.dataset.starFormat === 'compact');
      el.classList.add('has-value');
    });
  }

  function applyLanguage(lang, save) {
    currentLang = lang === 'en' ? 'en' : 'fr';
    root.lang = currentLang;
    $$('[data-i18n]').forEach((el) => { el.textContent = t(el.dataset.i18n); });
    $$('[data-i18n-html]').forEach((el) => { el.innerHTML = t(el.dataset.i18nHtml); });
    $$('[data-i18n-aria]').forEach((el) => { el.setAttribute('aria-label', t(el.dataset.i18nAria)); });
    $$('[data-i18n-alt]').forEach((el) => { el.alt = t(el.dataset.i18nAlt); });
    const title = $('title'); if (title) title.textContent = t('meta.title');
    const desc = $('meta[name="description"]'); if (desc) desc.setAttribute('content', t('meta.description'));
    const cur = $('#lang-current'); const other = $('#lang-other');
    if (cur) cur.textContent = currentLang === 'fr' ? 'FR' : 'EN';
    if (other) other.textContent = currentLang === 'fr' ? 'EN' : 'FR';
    const caption = $('#showreel-caption');
    if (caption) caption.textContent = t(activeShowreel === 'cli' ? 'showcase.cli.caption' : 'showcase.app.caption');
    if (lightboxKey) {
      const cap = $('#lightbox-caption'); const img = $('#lightbox-image');
      if (cap) cap.textContent = t(lightboxKey);
      if (img) img.alt = t(lightboxKey);
    }
    $$('.copy-btn').forEach((btn) => {
      const span = $('span', btn);
      if (span) span.textContent = t('platform.terminal.copy_label');
      btn.classList.remove('is-copied');
    });
    updateThemeLabel(); updateMenuLabel(); updateMotionLabel(); renderStars();
    if (save) persist('ff-lang', currentLang);
  }

  function setTheme(theme, save) {
    root.dataset.theme = theme === 'light' ? 'light' : 'dark';
    const meta = $('meta[name="theme-color"]');
    if (meta) meta.setAttribute('content', theme === 'light' ? '#F3EDE2' : '#070709');
    updateThemeLabel();
    if (save) persist('ff-theme', root.dataset.theme);
  }

  function setPaused(next) {
    paused = !!next;
    root.classList.toggle('motion-paused', paused);
    updateMotionLabel();
  }

  function setMenu(open) {
    const nav = $('#mobile-nav'); const btn = $('#menu-toggle');
    if (!nav || !btn) return;
    menuOpen = !!open;
    nav.classList.toggle('is-open', menuOpen);
    btn.setAttribute('aria-expanded', String(menuOpen));
    updateMenuLabel();
  }

  // The first button names the device the visitor is on.
  let device = '';
  function renderInstall() {
    const label = $('.hero__actions .btn-primary span');
    const tab = device && $(`.platform-tab[data-platform="${device}"] span`);
    if (label && tab) label.textContent = t('hero.download_for') + tab.textContent;
  }

  function selectPlatform(key, focus) {
    const tabs = $$('.platform-tab');
    const panels = $$('.platform-panel');
    if (!tabs.some((tab) => tab.dataset.platform === key)) return;
    activePlatform = key;
    tabs.forEach((tab) => {
      const on = tab.dataset.platform === key;
      tab.classList.toggle('is-active', on);
      tab.setAttribute('aria-selected', String(on));
      tab.tabIndex = on ? 0 : -1;
      if (on && focus) tab.focus();
    });
    panels.forEach((panel) => panel.classList.toggle('is-active', panel.dataset.platform === key));
  }

  function selectShowreel(key) {
    const tab = $(`.showreel__tab[data-showreel="${key}"]`);
    const video = $('#showreel-video');
    const caption = $('#showreel-caption');
    if (!tab || !video) return;
    activeShowreel = key === 'cli' ? 'cli' : 'app';
    $$('.showreel__tab').forEach((b) => {
      const on = b.dataset.showreel === activeShowreel;
      b.classList.toggle('is-active', on);
      b.setAttribute('aria-selected', String(on));
      b.tabIndex = on ? 0 : -1;
    });
    if (video.dataset.current !== activeShowreel) {
      video.pause();
      const source = $('source', video);
      if (source) source.src = tab.dataset.src;
      else video.src = tab.dataset.src;
      video.poster = tab.dataset.poster;
      video.load();
      video.dataset.current = activeShowreel;
    }
    if (caption) caption.textContent = t(activeShowreel === 'cli' ? 'showcase.cli.caption' : 'showcase.app.caption');
    video.setAttribute('aria-label', t('showcase.video_aria'));
  }

  function legacyCopy(text) {
    return new Promise((resolve, reject) => {
      try {
        const ta = document.createElement('textarea');
        ta.value = text; ta.style.position = 'fixed'; ta.style.opacity = '0';
        document.body.appendChild(ta); ta.focus(); ta.select();
        const ok = document.execCommand('copy'); ta.remove();
        ok ? resolve() : reject(new Error('copy failed'));
      } catch (e) { reject(e); }
    });
  }

  function copyText(text) {
    if (navigator.clipboard && window.isSecureContext) {
      return navigator.clipboard.writeText(text).catch(() => legacyCopy(text));
    }
    return legacyCopy(text);
  }

  const start = () => {
    root.dataset.ready = '1';
    root.classList.add('js');
    const header = $('#site-header'); const menuBtn = $('#menu-toggle'); const mobileNav = $('#mobile-nav');
    const themeBtn = $('#theme-toggle'); const langBtn = $('#lang-toggle');
    const back = $('#back-to-top'); const motionBtn = $('#motion-toggle');
    const progress = $('.scroll-progress');
    const hero = $('.hero');

    applyLanguage(currentLang, false);
    setTheme(root.dataset.theme, false);
    if (reduceMotion) setPaused(true);

    if (themeBtn) themeBtn.addEventListener('click', () => setTheme(root.dataset.theme === 'light' ? 'dark' : 'light', true));
    if (langBtn) langBtn.addEventListener('click', () => { applyLanguage(currentLang === 'fr' ? 'en' : 'fr', true); renderInstall(); });
    if (menuBtn) menuBtn.addEventListener('click', () => setMenu(!menuOpen));
    if (mobileNav) $$('a', mobileNav).forEach((a) => a.addEventListener('click', () => setMenu(false)));
    document.addEventListener('keydown', (event) => { if (event.key === 'Escape' && menuOpen) setMenu(false); });
    window.addEventListener('resize', () => { if (window.innerWidth > 1100 && menuOpen) setMenu(false); });
    if (motionBtn) motionBtn.addEventListener('click', () => setPaused(!paused));
    if (back) back.addEventListener('click', () => window.scrollTo({ top: 0, behavior: reduceMotion ? 'auto' : 'smooth' }));

    // Header state, back-to-top, and progress fallback (CSS handles progress when supported).
    const supportsScrollTimeline = window.CSS && CSS.supports && CSS.supports('animation-timeline', 'scroll()');
    const updateScroll = () => {
      if (header) header.classList.toggle('is-scrolled', window.scrollY > 12);
      if (back) back.classList.toggle('is-visible', window.scrollY > 720);
      if (!supportsScrollTimeline && progress) {
        const max = document.documentElement.scrollHeight - window.innerHeight;
        progress.style.transform = 'scaleX(' + (max > 0 ? Math.min(1, window.scrollY / max) : 0) + ')';
      }
    };
    updateScroll();
    window.addEventListener('scroll', updateScroll, { passive: true });

    // Platform tabs.
    const platformTabs = $$('.platform-tab');
    platformTabs.forEach((tab, index) => {
      tab.addEventListener('click', () => selectPlatform(tab.dataset.platform));
      tab.addEventListener('keydown', (event) => {
        if (!['ArrowDown', 'ArrowRight', 'ArrowUp', 'ArrowLeft', 'Home', 'End'].includes(event.key)) return;
        event.preventDefault();
        let next = index;
        if (event.key === 'Home') next = 0;
        else if (event.key === 'End') next = platformTabs.length - 1;
        else if (event.key === 'ArrowDown' || event.key === 'ArrowRight') next = (index + 1) % platformTabs.length;
        else next = (index - 1 + platformTabs.length) % platformTabs.length;
        selectPlatform(platformTabs[next].dataset.platform, true);
      });
    });
    const ua = navigator.userAgent || '';
    let detected = '';
    if (/iphone|ipad|ipod/i.test(ua)) detected = 'ios';
    else if (/android/i.test(ua)) detected = 'android';
    else if (/windows/i.test(ua)) detected = 'windows';
    else if (/macintosh|mac os x/i.test(ua)) detected = 'macos';
    else if (/linux/i.test(ua)) detected = 'linux';
    device = detected;
    renderInstall();
    if (detected) selectPlatform(detected);
    else selectPlatform('windows');

    // Showreel tabs.
    const showreelTabs = $$('.showreel__tab');
    showreelTabs.forEach((tab, index) => {
      tab.addEventListener('click', () => selectShowreel(tab.dataset.showreel));
      tab.addEventListener('keydown', (event) => {
        if (!['ArrowRight', 'ArrowLeft', 'Home', 'End'].includes(event.key)) return;
        event.preventDefault();
        let next = index;
        if (event.key === 'Home') next = 0;
        else if (event.key === 'End') next = showreelTabs.length - 1;
        else if (event.key === 'ArrowRight') next = (index + 1) % showreelTabs.length;
        else next = (index - 1 + showreelTabs.length) % showreelTabs.length;
        selectShowreel(showreelTabs[next].dataset.showreel);
        showreelTabs[next].focus();
      });
    });

    // Copy the CLI command.
    $$('.copy-btn').forEach((btn) => {
      btn.addEventListener('click', () => {
        const target = $(btn.dataset.copy);
        if (!target) return;
        copyText(target.innerText).then(() => {
          const span = $('span', btn);
          if (span) span.textContent = t('platform.terminal.copied');
          btn.classList.add('is-copied');
          clearTimeout(copyTimer);
          copyTimer = setTimeout(() => {
            if (span) span.textContent = t('platform.terminal.copy_label');
            btn.classList.remove('is-copied');
          }, 1800);
        }).catch(() => {});
      });
    });

    // Reveal on scroll.
    const reveals = $$('.reveal');
    if (!('IntersectionObserver' in window) || reduceMotion) {
      reveals.forEach((el) => el.classList.add('is-visible'));
    } else {
      const revealObserver = new IntersectionObserver((entries, observer) => {
        entries.forEach((entry) => {
          if (entry.isIntersecting) { entry.target.classList.add('is-visible'); observer.unobserve(entry.target); }
        });
      }, { threshold: 0.07, rootMargin: '0px 0px -40px 0px' });
      reveals.forEach((el) => revealObserver.observe(el));
    }

    // Highlight the section currently in view.
    const sections = $$('main section[id]');
    const navLinks = $$('.nav a');
    if ('IntersectionObserver' in window && sections.length) {
      const spy = new IntersectionObserver((entries) => {
        entries.forEach((entry) => {
          if (!entry.isIntersecting) return;
          navLinks.forEach((a) => a.classList.toggle('is-active', a.getAttribute('href') === '#' + entry.target.id));
        });
      }, { rootMargin: '-30% 0px -60% 0px', threshold: 0 });
      sections.forEach((section) => spy.observe(section));
    }

    // Subtle 3D tilt on cards and device stages.
    if (!reduceMotion && finePointer) {
      $$('[data-tilt]').forEach((el) => {
        el.addEventListener('pointermove', (event) => {
          const r = el.getBoundingClientRect();
          const x = (event.clientX - r.left) / r.width - .5;
          const y = (event.clientY - r.top) / r.height - .5;
          el.style.setProperty('--ry', (x * 7).toFixed(2) + 'deg');
          el.style.setProperty('--rx', (-y * 5).toFixed(2) + 'deg');
        });
        el.addEventListener('pointerleave', () => {
          el.style.setProperty('--ry', '0deg');
          el.style.setProperty('--rx', '0deg');
        });
      });
      if (hero) {
        hero.addEventListener('pointermove', (event) => {
          const r = hero.getBoundingClientRect();
          hero.style.setProperty('--mx', ((event.clientX - r.left) / r.width * 100).toFixed(1) + '%');
          hero.style.setProperty('--my', ((event.clientY - r.top) / r.height * 100).toFixed(1) + '%');
        });
      }
    }

    // GitHub stars; silently degrades if the public API is rate-limited.
    fetch('https://api.github.com/repos/freedy237/freeflix-cli', { headers: { Accept: 'application/vnd.github+json' } })
      .then((response) => response.ok ? response.json() : Promise.reject(new Error('GitHub API')))
      .then((data) => {
        if (data && typeof data.stargazers_count === 'number') {
          starTotal = data.stargazers_count;
          renderStars();
        }
      })
      .catch(() => {});

    // The links always lead to the last version whose files are online: a new
    // number is written here before its files are built.
    fetch('https://api.github.com/repos/freedy237/freeflix-cli/releases/latest', { headers: { Accept: 'application/vnd.github+json' } })
      .then((response) => response.ok ? response.json() : Promise.reject(new Error('GitHub API')))
      .then((data) => {
        const online = (/^app-v(\d+\.\d+\.\d+)$/.exec(data.tag_name || '') || [])[1];
        const label = $('.platform-version b');
        const written = label && label.textContent.trim();
        if (!online || !written || online === written) return;
        $$('a[href*="/releases/"]').forEach((link) => { link.href = link.href.split(written).join(online); });
        $$('.platform-version b, .meta-item').forEach((el) => {
          if (el.textContent.trim() === written) el.textContent = online;
        });
      })
      .catch(() => {});

    // One page of the application, on a computer and on a phone.
    let screen = 'home';
    const screenTabs = $$('.screens__tab');
    const showScreen = (name, focus) => {
      screen = name;
      screenTabs.forEach((tab) => {
        const on = tab.dataset.screen === name;
        tab.classList.toggle('is-active', on);
        tab.setAttribute('aria-selected', String(on));
        tab.tabIndex = on ? 0 : -1;
        if (on && focus) tab.focus();
      });
      $('#screens-view').setAttribute('aria-labelledby', `screen-${name}`);
      ['desk', 'phone'].forEach((kind) => {
        const picture = $(`#screens-${kind} img`);
        const next = new Image();
        next.onload = () => {
          if (screen !== name) return;
          picture.src = next.src;
          if (!reduceMotion && picture.animate) picture.animate([{ opacity: 0.2 }, { opacity: 1 }], { duration: 260, easing: 'ease-out' });
        };
        next.src = `screenshots/${kind}-${name}.webp`;
      });
    };
    screenTabs.forEach((tab, index) => {
      tab.addEventListener('click', () => showScreen(tab.dataset.screen));
      tab.addEventListener('keydown', (event) => {
        const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key];
        if (!step) return;
        event.preventDefault();
        showScreen(screenTabs[(index + step + screenTabs.length) % screenTabs.length].dataset.screen, true);
      });
    });

    // Gallery lightbox.
    const dialog = $('#lightbox'); const image = $('#lightbox-image'); const caption = $('#lightbox-caption'); const closeBtn = $('#lightbox-close');
    if (dialog && image && caption) {
      const close = () => { if (dialog.open) dialog.close(); };
      const open = (button) => {
        lightboxKey = `screens.${screen}.text`;
        image.src = $('img', button).src;
        image.alt = t(lightboxKey);
        caption.textContent = t(lightboxKey);
        if (typeof dialog.showModal === 'function') dialog.showModal();
        else dialog.setAttribute('open', '');
      };
      $$('#screens-desk, #screens-phone').forEach((button) => button.addEventListener('click', () => open(button)));
      if (closeBtn) closeBtn.addEventListener('click', close);
      dialog.addEventListener('click', (event) => { if (event.target === dialog) close(); });
      dialog.addEventListener('close', () => { lightboxKey = ''; image.src = ''; });
    }

    // The posters in 3D weigh more than all the rest: they come last.
    const loadStage = () => import('./hero3d.js').catch(() => {});
    if (document.readyState === 'complete') loadStage();
    else window.addEventListener('load', loadStage, { once: true });
  };

  // The script is deferred: the page is already there. DOMContentLoaded would
  // come later.
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start);
  else start();
})();
