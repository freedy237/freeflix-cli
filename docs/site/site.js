(() => {
  'use strict';

  const root = document.documentElement;
  const $ = (sel, scope = document) => scope.querySelector(sel);
  const $$ = (sel, scope = document) => Array.from(scope.querySelectorAll(sel));
  const prefersReduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  let currentLang = root.lang === 'en' ? 'en' : 'fr';
  let menuOpen = false;
  let starTotal = null;
  let lightboxKey = '';

  const translations = {
    fr: {
      'meta.title': 'FreeFlix — Films, séries, animes et matchs. Gratuit, sans compte.',
      'meta.description': 'FreeFlix : films, séries, animes et matchs en direct. Application desktop/mobile et terminal, gratuite, sans compte, sans pub, sans abonnement.',
      'skip': 'Aller au contenu',
      'nav.features': 'Fonctionnalités',
      'nav.showcase': 'En images',
      'nav.download': 'Télécharger',
      'nav.community': 'Communauté',
      'nav.faq': 'FAQ',
      'nav.download_mobile': 'Télécharger FreeFlix',
      'nav.star': 'Étoile',
      'nav.star_aria': 'Mettre une étoile à FreeFlix sur GitHub',
      'nav.lang_aria': 'Changer de langue',
      'nav.main_aria': 'Navigation',
      'nav.mobile_aria': 'Navigation mobile',
      'nav.menu_open': 'Ouvrir le menu',
      'nav.menu_close': 'Fermer le menu',
      'theme.to_light': 'Activer le thème clair',
      'theme.to_dark': 'Activer le thème sombre',
      'hero.eyebrow': 'Open source · Gratuit · Sans compte',
      'hero.title': 'Tout ce que tu aimes regarder,<br><em>sans compte, sans pub.</em>',
      'hero.lead': 'Films, séries, animes et matchs en direct. FreeFlix réunit l’application desktop/mobile et le terminal, avec tes sources, ton historique et tes téléchargements.',
      'hero.download': 'Télécharger FreeFlix',
      'hero.whatsapp': 'Rejoindre WhatsApp',
      'hero.badge1': 'GPLv3',
      'hero.badge2': 'Sans télémétrie',
      'hero.badge3': 'Sans inscription',
      'hero.note': 'Windows, macOS, Linux, Android, iPhone et terminal.',
      'hero.visual_aria': 'Aperçu de FreeFlix',
      'hero.chip': '2 clients, une seule mémoire',
      'hero.window': 'FreeFlix · accueil',
      'hero.image_alt': 'Accueil de l’application FreeFlix',
      'hero.phone_alt': 'FreeFlix sur téléphone',
      'stats.clients': 'clients · app + terminal',
      'stats.platforms': 'systèmes couverts',
      'stats.ads': 'pub, compte, abonnement',
      'stats.sources': 'sources dans le terminal',
      'features.kicker': 'Pourquoi FreeFlix',
      'features.title': 'Une app pensée pour regarder, pas pour te vendre.',
      'features.sub': 'Deux clients, une seule expérience. Le même historique, la même reprise, les mêmes réglages.',
      'features.f1.title': 'Deux clients, une mémoire',
      'features.f1.text': 'L’application et le terminal partagent l’historique, la reprise de lecture, les réglages et les téléchargements.',
      'features.f2.title': 'Sans compte, sans pub',
      'features.f2.text': 'Pas d’inscription, pas de publicité, pas d’abonnement. Tu ouvres, tu regardes.',
      'features.f3.title': 'Fiches complètes',
      'features.f3.text': 'Synopsis, genres, année, casting, saisons et langues : tout ce qu’il faut pour choisir.',
      'features.f4.title': 'Téléchargements',
      'features.f4.text': 'Télécharge un film, un épisode ou une saison entière. Reprise après coupure, fichiers rangés, lecture hors ligne.',
      'features.f5.title': 'Live, programme et TV',
      'features.f5.text': 'Animes de la semaine, matchs en direct, chaînes du monde, Chromecast et DLNA.',
      'features.f6.title': 'Ouvert, pour toujours',
      'features.f6.text': 'Code source sous GPLv3, sans télémétrie. Les sources et les lecteurs évoluent avec la communauté.',
      'showcase.kicker': 'En images',
      'showcase.title': 'Regarde FreeFlix en action.',
      'showcase.sub': 'Des vidéos et des captures réelles de l’application et du terminal.',
      'showcase.app.tag': 'Application',
      'showcase.app.title': 'L’application',
      'showcase.app.desc': 'Desktop, Android, iPhone : fiches complètes, lecteur, programme, téléchargements.',
      'showcase.app.aria': 'Démo de l’application FreeFlix',
      'showcase.cli.tag': 'Terminal',
      'showcase.cli.title': 'Le terminal',
      'showcase.cli.desc': 'La TUI historique : 10 sources, torrents, Live TV, Anime4K et diagnostic.',
      'showcase.cli.aria': 'Démo du terminal FreeFlix',
      'gallery.title': 'Galerie',
      'gallery.sub': 'Clique sur une image pour l’agrandir.',
      'gallery.zoom': 'Agrandir l’image',
      'gallery.close': 'Fermer',
      'gallery.tag.home': 'Accueil',
      'gallery.tag.search': 'Recherche',
      'gallery.tag.schedule': 'Programme',
      'gallery.tag.cli': 'Terminal',
      'gallery.tag.phone': 'Téléphone',
      'gallery.alt.home': 'Accueil de l’application FreeFlix',
      'gallery.alt.search': 'Recherche multi-sources avec filtres et affiches',
      'gallery.alt.schedule': 'Programme des animes et matchs',
      'gallery.alt.cli': 'Interface terminal FreeFlix',
      'gallery.alt.phone': 'FreeFlix sur téléphone',
      'gallery.cap.home': 'Accueil de l’application FreeFlix',
      'gallery.cap.search': 'Recherche multi-sources avec filtres et affiches',
      'gallery.cap.schedule': 'Programme : animes de la semaine et matchs',
      'gallery.cap.cli': 'Interface terminal FreeFlix',
      'gallery.cap.phone': 'FreeFlix sur téléphone : accueil, fiche, programme et téléchargements',
      'download.kicker': 'Télécharger',
      'download.title': 'Ton prochain film commence ici.',
      'download.sub': 'Choisis ta plateforme. Aucun compte, aucun paiement.',
      'download.version': 'Dernière version publiée :',
      'download.recommended': 'Recommandé pour ton appareil',
      'download.more': 'Toutes les versions',
      'download.signature': 'Les installateurs Windows et macOS ne sont pas signés. SmartScreen ou Gatekeeper demandent une confirmation. Les versions ARM sont disponibles dans la release ARM.',
      'download.windows.desc': 'Windows 10/11 · x64',
      'download.windows.primary': 'Installer Windows (x64)',
      'download.windows.secondary': 'Windows 11 ARM64',
      'download.windows.note': 'Installateur non signé : SmartScreen peut demander une confirmation.',
      'download.mac.desc': 'Apple Silicon',
      'download.mac.primary': 'Télécharger le DMG',
      'download.mac.note': 'Non signé : Gatekeeper peut demander une confirmation.',
      'download.linux.desc': 'Debian, Ubuntu, Fedora',
      'download.linux.primary': '.deb amd64',
      'download.linux.secondary': '.rpm x86_64',
      'download.linux.arm': 'Linux ARM64',
      'download.linux.note': 'Le RPM dépend de gtk3, mpv-libs, ffmpeg et yt-dlp (RPM Fusion).',
      'download.android.desc': 'Android 7 ou plus récent',
      'download.android.primary': 'Télécharger l’APK',
      'download.android.note': 'APK de préversion signé debug.',
      'download.ios.desc': 'iOS 15 ou plus récent',
      'download.ios.primary': 'Télécharger l’IPA',
      'download.ios.guide': 'Guide d’installation iPhone (PDF)',
      'download.ios.note': 'Avec un Apple ID gratuit, l’app expire après 7 jours. Re-signez-la avec iloader avant expiration.',
      'download.cli.title': 'FreeFlix CLI',
      'download.cli.desc': 'Le client historique : 10 sources, torrents, Live TV, Anime4K et notifications.',
      'download.cli.desc2': 'Le client historique, complet : 10 sources, torrents, Live TV, Anime4K et notifications.',
      'download.cli.link': 'Voir sur PyPI',
      'download.cli.install': 'Installer avec uv :',
      'download.cli.note': 'Nécessite Python 3.9+ et uv. Une seule commande installe le CLI.',
      'download.cli.note2': 'Le CLI s’installe avec une seule commande.',
      'download.cli.copy': 'Copier',
      'download.cli.copied': 'Copié !',
      'community.kicker': 'Communauté',
      'community.title': 'FreeFlix grandit avec vous.',
      'community.sub': 'Un bug, une idée, un retour ? Le groupe WhatsApp est le point de rencontre.',
      'community.whatsapp.title': 'Groupe WhatsApp',
      'community.whatsapp.text': 'Entraide, retours, annonces et nouvelles versions. Rejoins la communauté.',
      'community.whatsapp.button': 'Rejoindre le groupe',
      'community.github.title': 'GitHub',
      'community.github.text': 'Le code est ouvert. Une étoile aide le projet à être visible.',
      'community.github.button': 'Mettre une étoile',
      'community.github.aria': 'Mettre une étoile au projet FreeFlix sur GitHub',
      'community.donate.title': 'Faire un don',
      'community.donate.text': 'FreeFlix est gratuit et le restera. Pour soutenir le projet, contacte l’administrateur du groupe WhatsApp.',
      'community.donate.button': 'Contacter l’admin',
      'community.donate.note': 'Aucun paiement n’est demandé sur ce site.',
      'faq.kicker': 'Questions fréquentes',
      'faq.title': 'Tout ce qu’il faut savoir.',
      'faq.q1': 'FreeFlix est-il vraiment gratuit ?',
      'faq.a1': 'Oui. Pas de compte, pas de publicité, pas d’abonnement. Tu peux soutenir le projet par un don facultatif en contactant l’administrateur du groupe WhatsApp.',
      'faq.q2': 'Ai-je besoin d’un compte ou d’un abonnement ?',
      'faq.a2': 'Non. FreeFlix s’utilise sans inscription. Les seules données conservées sont celles de ton historique et de tes réglages, sur ta machine.',
      'faq.q3': 'FreeFlix héberge-t-il des films ou des séries ?',
      'faq.a3': 'Non. FreeFlix est un outil de recherche qui affiche des liens et des métadonnées provenant de sites tiers indépendants. Il n’héberge aucun média.',
      'faq.q4': 'Pourquoi l’app iPhone expire-t-elle après 7 jours ?',
      'faq.a4': 'Avec un Apple ID gratuit, le certificat de développement est valable 7 jours. L’app doit être re-signée avec iloader avant expiration. Le <a href="FreeFlix-iPhone-Install-Guide.pdf">guide PDF</a> détaille la procédure.',
      'faq.q5': 'Pourquoi Windows ou macOS affiche-t-il un avertissement ?',
      'faq.a5': 'Les installateurs ne sont pas signés. SmartScreen et Gatekeeper demandent une confirmation. Le code reste ouvert et vérifiable sur GitHub.',
      'faq.q6': 'Puis-je contribuer ?',
      'faq.a6': 'Oui. Ouvre une issue ou une pull request sur GitHub, mets une étoile au projet, ou rejoins le groupe WhatsApp pour en parler.',
      'footer.tagline': 'Films, séries, animes et matchs. Gratuit, ouvert, sans compte.',
      'footer.releases': 'Versions',
      'footer.license': 'Licence',
      'footer.disclaimer': '<strong>FreeFlix n’héberge aucun média.</strong> Il affiche des liens et des métadonnées provenant de sites tiers indépendants. L’utilisateur reste responsable du respect des lois de son pays.',
      'footer.rights': 'FreeFlix · 2025',
      'footer.made': 'GPLv3 · Fait avec soin.',
      'backtotop': 'Revenir en haut'
    },
    en: {
      'meta.title': 'FreeFlix — Movies, series, anime and matches. Free, no account.',
      'meta.description': 'FreeFlix: movies, series, anime and live matches. Desktop/mobile app and terminal, free, no account, no ads, no subscription.',
      'skip': 'Skip to content',
      'nav.features': 'Features',
      'nav.showcase': 'See it',
      'nav.download': 'Download',
      'nav.community': 'Community',
      'nav.faq': 'FAQ',
      'nav.download_mobile': 'Download FreeFlix',
      'nav.star': 'Star',
      'nav.star_aria': 'Star FreeFlix on GitHub',
      'nav.lang_aria': 'Switch language',
      'nav.main_aria': 'Navigation',
      'nav.mobile_aria': 'Mobile navigation',
      'nav.menu_open': 'Open menu',
      'nav.menu_close': 'Close menu',
      'theme.to_light': 'Switch to light theme',
      'theme.to_dark': 'Switch to dark theme',
      'hero.eyebrow': 'Open source · Free · No account',
      'hero.title': 'Everything you love to watch,<br><em>no account, no ads.</em>',
      'hero.lead': 'Movies, series, anime and live matches. FreeFlix brings together the desktop/mobile app and the terminal, with your sources, history and downloads.',
      'hero.download': 'Download FreeFlix',
      'hero.whatsapp': 'Join WhatsApp',
      'hero.badge1': 'GPLv3',
      'hero.badge2': 'No telemetry',
      'hero.badge3': 'No sign-up',
      'hero.note': 'Windows, macOS, Linux, Android, iPhone and terminal.',
      'hero.visual_aria': 'FreeFlix preview',
      'hero.chip': '2 clients, one memory',
      'hero.window': 'FreeFlix · home',
      'hero.image_alt': 'FreeFlix app home',
      'hero.phone_alt': 'FreeFlix on a phone',
      'stats.clients': 'clients · app + terminal',
      'stats.platforms': 'platforms covered',
      'stats.ads': 'ads, account, subscription',
      'stats.sources': 'sources in the terminal',
      'features.kicker': 'Why FreeFlix',
      'features.title': 'An app made for watching, not for selling you.',
      'features.sub': 'Two clients, one experience. The same history, the same resume point, the same settings.',
      'features.f1.title': 'Two clients, one memory',
      'features.f1.text': 'The app and the terminal share history, playback position, settings and downloads.',
      'features.f2.title': 'No account, no ads',
      'features.f2.text': 'No sign-up, no advertising, no subscription. Open it and watch.',
      'features.f3.title': 'Complete pages',
      'features.f3.text': 'Synopsis, genres, year, cast, seasons and languages: everything you need to choose.',
      'features.f4.title': 'Downloads',
      'features.f4.text': 'Download a movie, an episode or a whole season. Resume after a cut, organised files, offline playback.',
      'features.f5.title': 'Live, schedule and TV',
      'features.f5.text': 'Anime of the week, live matches, channels from around the world, Chromecast and DLNA.',
      'features.f6.title': 'Open, forever',
      'features.f6.text': 'GPLv3 source code, no telemetry. Sources and players evolve with the community.',
      'showcase.kicker': 'See it in action',
      'showcase.title': 'See FreeFlix in action.',
      'showcase.sub': 'Videos and real captures of the app and the terminal.',
      'showcase.app.tag': 'App',
      'showcase.app.title': 'The app',
      'showcase.app.desc': 'Desktop, Android, iPhone: complete pages, player, schedule, downloads.',
      'showcase.app.aria': 'FreeFlix app demo',
      'showcase.cli.tag': 'Terminal',
      'showcase.cli.title': 'The terminal',
      'showcase.cli.desc': 'The historic TUI: 10 sources, torrents, Live TV, Anime4K and diagnostics.',
      'showcase.cli.aria': 'FreeFlix terminal demo',
      'gallery.title': 'Gallery',
      'gallery.sub': 'Click an image to enlarge it.',
      'gallery.zoom': 'Enlarge image',
      'gallery.close': 'Close',
      'gallery.tag.home': 'Home',
      'gallery.tag.search': 'Search',
      'gallery.tag.schedule': 'Schedule',
      'gallery.tag.cli': 'Terminal',
      'gallery.tag.phone': 'Phone',
      'gallery.alt.home': 'FreeFlix app home',
      'gallery.alt.search': 'Multi-source search with filters and posters',
      'gallery.alt.schedule': 'Anime and matches schedule',
      'gallery.alt.cli': 'FreeFlix terminal interface',
      'gallery.alt.phone': 'FreeFlix on a phone',
      'gallery.cap.home': 'FreeFlix app home',
      'gallery.cap.search': 'Multi-source search with filters and posters',
      'gallery.cap.schedule': 'Schedule: anime of the week and matches',
      'gallery.cap.cli': 'FreeFlix terminal interface',
      'gallery.cap.phone': 'FreeFlix on a phone: home, details, schedule and downloads',
      'download.kicker': 'Download',
      'download.title': 'Your next movie starts here.',
      'download.sub': 'Choose your platform. No account, no payment.',
      'download.version': 'Latest published version:',
      'download.recommended': 'Recommended for your device',
      'download.more': 'All releases',
      'download.signature': 'The Windows and macOS installers are not signed. SmartScreen or Gatekeeper will ask for confirmation. ARM builds are in the ARM release.',
      'download.windows.desc': 'Windows 10/11 · x64',
      'download.windows.primary': 'Install Windows (x64)',
      'download.windows.secondary': 'Windows 11 ARM64',
      'download.windows.note': 'Unsigned installer: SmartScreen may ask for confirmation.',
      'download.mac.desc': 'Apple Silicon',
      'download.mac.primary': 'Download DMG',
      'download.mac.note': 'Unsigned: Gatekeeper may ask for confirmation.',
      'download.linux.desc': 'Debian, Ubuntu, Fedora',
      'download.linux.primary': '.deb amd64',
      'download.linux.secondary': '.rpm x86_64',
      'download.linux.arm': 'Linux ARM64',
      'download.linux.note': 'The RPM package depends on gtk3, mpv-libs, ffmpeg and yt-dlp (RPM Fusion).',
      'download.android.desc': 'Android 7 or newer',
      'download.android.primary': 'Download APK',
      'download.android.note': 'Preview APK signed with a debug key.',
      'download.ios.desc': 'iOS 15 or newer',
      'download.ios.primary': 'Download IPA',
      'download.ios.guide': 'iPhone installation guide (PDF)',
      'download.ios.note': 'With a free Apple ID, the app expires after 7 days. Re-sign it with iloader before it expires.',
      'download.cli.title': 'FreeFlix CLI',
      'download.cli.desc': 'The historic client: 10 sources, torrents, Live TV, Anime4K and notifications.',
      'download.cli.desc2': 'The full historic client: 10 sources, torrents, Live TV, Anime4K and notifications.',
      'download.cli.link': 'View on PyPI',
      'download.cli.install': 'Install with uv:',
      'download.cli.note': 'Requires Python 3.9+ and uv. One command installs the CLI.',
      'download.cli.note2': 'The CLI installs with a single command.',
      'download.cli.copy': 'Copy',
      'download.cli.copied': 'Copied!',
      'community.kicker': 'Community',
      'community.title': 'FreeFlix grows with you.',
      'community.sub': 'A bug, an idea, feedback? The WhatsApp group is where we meet.',
      'community.whatsapp.title': 'WhatsApp group',
      'community.whatsapp.text': 'Help, feedback, announcements and new versions. Join the community.',
      'community.whatsapp.button': 'Join the group',
      'community.github.title': 'GitHub',
      'community.github.text': 'The code is open. A star helps the project get noticed.',
      'community.github.button': 'Star the project',
      'community.github.aria': 'Star the FreeFlix project on GitHub',
      'community.donate.title': 'Donate',
      'community.donate.text': 'FreeFlix is free and will stay free. To support the project, contact the WhatsApp group admin.',
      'community.donate.button': 'Contact the admin',
      'community.donate.note': 'No payment is requested on this site.',
      'faq.kicker': 'Frequently asked questions',
      'faq.title': 'Everything you need to know.',
      'faq.q1': 'Is FreeFlix really free?',
      'faq.a1': 'Yes. No account, no advertising, no subscription. You can support the project with an optional donation by contacting the WhatsApp group admin.',
      'faq.q2': 'Do I need an account or a subscription?',
      'faq.a2': 'No. FreeFlix works without sign-up. The only data kept is your history and settings, on your machine.',
      'faq.q3': 'Does FreeFlix host movies or series?',
      'faq.a3': 'No. FreeFlix is a search tool that shows links and metadata from independent third-party sites. It hosts no media.',
      'faq.q4': 'Why does the iPhone app expire after 7 days?',
      'faq.a4': 'With a free Apple ID, the development certificate is valid for 7 days. The app must be re-signed with iloader before it expires. The <a href="FreeFlix-iPhone-Install-Guide.pdf">PDF guide</a> explains the procedure.',
      'faq.q5': 'Why do Windows or macOS show a warning?',
      'faq.a5': 'The installers are not signed. SmartScreen and Gatekeeper ask for confirmation. The source remains open and verifiable on GitHub.',
      'faq.q6': 'Can I contribute?',
      'faq.a6': 'Yes. Open an issue or a pull request on GitHub, star the project, or join the WhatsApp group to talk about it.',
      'footer.tagline': 'Movies, series, anime and matches. Free, open, no account.',
      'footer.releases': 'Releases',
      'footer.license': 'License',
      'footer.disclaimer': '<strong>FreeFlix hosts no media.</strong> It displays links and metadata from independent third-party sites. You remain responsible for complying with the laws of your country.',
      'footer.rights': 'FreeFlix · 2025',
      'footer.made': 'GPLv3 · Made with care.',
      'backtotop': 'Back to top'
    }
  };

  function t(key) {
    return (translations[currentLang] && translations[currentLang][key]) || translations.fr[key] || key;
  }

  function persist(key, value) {
    try { localStorage.setItem(key, value); } catch (e) {}
    try {
      const url = new URL(location.href);
      if (value === 'fr' || value === 'dark') url.searchParams.delete(key === 'ff-lang' ? 'lang' : 'theme');
      else url.searchParams.set(key === 'ff-lang' ? 'lang' : 'theme', value);
      history.replaceState(null, '', url);
    } catch (e) {}
  }

  function updateThemeLabel() {
    const btn = $('#theme-toggle');
    if (!btn) return;
    const dark = root.dataset.theme !== 'light';
    btn.setAttribute('aria-label', t(dark ? 'theme.to_light' : 'theme.to_dark'));
  }

  function updateMenuLabel() {
    const btn = $('#menu-toggle');
    if (!btn) return;
    btn.setAttribute('aria-label', t(menuOpen ? 'nav.menu_close' : 'nav.menu_open'));
  }

  function updateStarCounts() {
    $$('[data-star-count]').forEach((el) => {
      if (starTotal === null) { el.textContent = ''; return; }
      try {
        el.textContent = new Intl.NumberFormat(currentLang, { notation: 'compact', maximumFractionDigits: 1 }).format(starTotal);
      } catch (e) {
        el.textContent = String(starTotal);
      }
    });
  }

  function applyLanguage(lang, save) {
    currentLang = lang === 'en' ? 'en' : 'fr';
    root.lang = currentLang;
    $$('[data-i18n]').forEach((el) => { el.textContent = t(el.dataset.i18n); });
    $$('[data-i18n-html]').forEach((el) => { el.innerHTML = t(el.dataset.i18nHtml); });
    $$('[data-i18n-aria]').forEach((el) => { el.setAttribute('aria-label', t(el.dataset.i18nAria)); });
    $$('[data-i18n-alt]').forEach((el) => { el.alt = t(el.dataset.i18nAlt); });

    const title = $('title');
    if (title) title.textContent = t('meta.title');
    const desc = $('meta[name="description"]');
    if (desc) desc.setAttribute('content', t('meta.description'));

    const cur = $('#lang-current');
    const other = $('#lang-other');
    if (cur) cur.textContent = currentLang === 'fr' ? 'FR' : 'EN';
    if (other) other.textContent = currentLang === 'fr' ? 'EN' : 'FR';

    $$('.copy-btn').forEach((btn) => { btn.textContent = t('download.cli.copy'); });
    updateThemeLabel();
    updateMenuLabel();
    updateStarCounts();
    if (lightboxKey) {
      const cap = $('#lightbox-caption');
      const img = $('#lightbox-image');
      if (cap) cap.textContent = t(lightboxKey);
      if (img) img.alt = t(lightboxKey);
    }
    if (save) persist('ff-lang', currentLang);
  }

  function setTheme(theme, save) {
    root.dataset.theme = theme === 'light' ? 'light' : 'dark';
    updateThemeLabel();
    const meta = $('meta[name="theme-color"]');
    if (meta) meta.setAttribute('content', theme === 'light' ? '#F8F2E8' : '#0B0B0F');
    if (save) persist('ff-theme', root.dataset.theme);
  }

  function setMenu(open) {
    const nav = $('#mobile-nav');
    const btn = $('#menu-toggle');
    if (!nav || !btn) return;
    menuOpen = !!open;
    nav.classList.toggle('is-open', menuOpen);
    btn.setAttribute('aria-expanded', String(menuOpen));
    updateMenuLabel();
  }

  function copyText(text) {
    if (navigator.clipboard && window.isSecureContext) return navigator.clipboard.writeText(text);
    return new Promise((resolve, reject) => {
      try {
        const ta = document.createElement('textarea');
        ta.value = text; ta.style.position = 'fixed'; ta.style.opacity = '0';
        document.body.appendChild(ta); ta.focus(); ta.select();
        const ok = document.execCommand('copy');
        ta.remove();
        ok ? resolve() : reject(new Error('copy failed'));
      } catch (e) { reject(e); }
    });
  }

  document.addEventListener('DOMContentLoaded', () => {
    const themeBtn = $('#theme-toggle');
    const langBtn = $('#lang-toggle');
    const menuBtn = $('#menu-toggle');
    const back = $('#back-to-top');
    const header = $('#site-header');
    const nav = $('#mobile-nav');

    applyLanguage(currentLang, false);
    updateThemeLabel();

    if (themeBtn) themeBtn.addEventListener('click', () => setTheme(root.dataset.theme === 'light' ? 'dark' : 'light', true));
    if (langBtn) langBtn.addEventListener('click', () => applyLanguage(currentLang === 'fr' ? 'en' : 'fr', true));
    if (menuBtn) menuBtn.addEventListener('click', () => setMenu(!menuOpen));
    if (nav) nav.querySelectorAll('a').forEach((a) => a.addEventListener('click', () => setMenu(false)));
    document.addEventListener('keydown', (event) => { if (event.key === 'Escape' && menuOpen) setMenu(false); });
    window.addEventListener('resize', () => { if (window.innerWidth > 980 && menuOpen) setMenu(false); });

    if (back) back.addEventListener('click', () => window.scrollTo({ top: 0, behavior: prefersReduced ? 'auto' : 'smooth' }));

    const onScroll = () => {
      if (header) header.classList.toggle('is-scrolled', window.scrollY > 8);
      if (back) back.classList.toggle('is-visible', window.scrollY > 650);
    };
    onScroll();
    window.addEventListener('scroll', onScroll, { passive: true });

    // Reveal sections and cards as they enter the viewport.
    const revealEls = $$('.reveal');
    if (!('IntersectionObserver' in window) || prefersReduced) {
      revealEls.forEach((el) => el.classList.add('is-visible'));
    } else {
      const revealObserver = new IntersectionObserver((entries, observer) => {
        entries.forEach((entry) => {
          if (entry.isIntersecting) { entry.target.classList.add('is-visible'); observer.unobserve(entry.target); }
        });
      }, { threshold: 0.08, rootMargin: '0px 0px -35px 0px' });
      revealEls.forEach((el) => revealObserver.observe(el));
    }

    // Highlight the current section in the primary navigation.
    const sections = $$('main section[id]');
    const navLinks = $$('.nav a');
    if ('IntersectionObserver' in window && sections.length) {
      const spy = new IntersectionObserver((entries) => {
        entries.forEach((entry) => {
          if (!entry.isIntersecting) return;
          navLinks.forEach((a) => a.classList.toggle('is-active', a.getAttribute('href') === '#' + entry.target.id));
        });
      }, { rootMargin: '-35% 0px -55% 0px', threshold: 0 });
      sections.forEach((section) => spy.observe(section));
    }

    // Subtle 3D tilt on the hero image; disabled for touch/reduced-motion.
    const stage = $('#hero-stage');
    const visual = $('.hero-visual');
    if (stage && visual && !prefersReduced && window.matchMedia('(pointer:fine)').matches) {
      visual.addEventListener('pointermove', (event) => {
        const r = visual.getBoundingClientRect();
        const x = (event.clientX - r.left) / r.width;
        const y = (event.clientY - r.top) / r.height;
        stage.style.setProperty('--ry', ((x - 0.5) * 6).toFixed(2) + 'deg');
        stage.style.setProperty('--rx', (-(y - 0.5) * 4).toFixed(2) + 'deg');
      });
      visual.addEventListener('pointerleave', () => {
        stage.style.setProperty('--ry', '0deg');
        stage.style.setProperty('--rx', '0deg');
      });
    }

    // Native-looking copy button for the CLI command.
    $$('.copy-btn').forEach((btn) => {
      let timer;
      btn.addEventListener('click', () => {
        const target = $(btn.dataset.copy);
        if (!target) return;
        copyText(target.innerText).then(() => {
          btn.textContent = t('download.cli.copied');
          clearTimeout(timer);
          timer = setTimeout(() => { btn.textContent = t('download.cli.copy'); }, 1800);
        }).catch(() => {
          btn.textContent = t('download.cli.copied');
          clearTimeout(timer);
          timer = setTimeout(() => { btn.textContent = t('download.cli.copy'); }, 1800);
        });
      });
    });

    // Recommend the platform matching the current device.
    const ua = navigator.userAgent || '';
    let os = '';
    if (/iphone|ipad|ipod/i.test(ua)) os = 'ios';
    else if (/android/i.test(ua)) os = 'android';
    else if (/windows/i.test(ua)) os = 'windows';
    else if (/macintosh|mac os x/i.test(ua)) os = 'macos';
    else if (/linux/i.test(ua)) os = 'linux';
    if (os) {
      const card = $(`.download-card[data-os="${os}"]`);
      if (card) card.classList.add('is-recommended');
    }

    // Star count from the GitHub API; the page remains useful if the API is rate-limited.
    fetch('https://api.github.com/repos/freedy237/freeflix-cli', { headers: { Accept: 'application/vnd.github+json' } })
      .then((response) => response.ok ? response.json() : Promise.reject(new Error('GitHub API')))
      .then((data) => {
        if (data && typeof data.stargazers_count === 'number') {
          starTotal = data.stargazers_count;
          updateStarCounts();
        }
      })
      .catch(() => {});

    // Gallery lightbox.
    const dialog = $('#lightbox');
    const lightboxImage = $('#lightbox-image');
    const lightboxCaption = $('#lightbox-caption');
    const closeLightbox = $('#lightbox-close');
    if (dialog && lightboxImage && lightboxCaption) {
      const close = () => { if (dialog.open) dialog.close(); };
      $$('.gallery-item').forEach((item) => {
        item.addEventListener('click', () => {
          lightboxImage.src = item.dataset.lightbox;
          lightboxKey = item.dataset.captionKey || '';
          lightboxImage.alt = t(lightboxKey);
          lightboxCaption.textContent = t(lightboxKey);
          if (typeof dialog.showModal === 'function') dialog.showModal();
          else dialog.setAttribute('open', '');
        });
      });
      if (closeLightbox) closeLightbox.addEventListener('click', close);
      dialog.addEventListener('click', (event) => { if (event.target === dialog) close(); });
      dialog.addEventListener('close', () => { lightboxKey = ''; lightboxImage.src = ''; });
    }
  });
})();
