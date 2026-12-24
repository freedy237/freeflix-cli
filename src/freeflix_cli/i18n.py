"""
Tiny i18n helper.

Wrap user-facing strings with `t("English source")`. When tracker
language is "fr", the dict below provides the French translation ;
otherwise the original string is returned untouched, so new strings
never break the app.

Add a key here once and prefix every call site with t(...).
"""

_FR = {
    "Sharper sixel preview": "Aperçu sixel plus net",
    "Modern player controls (ModernZ)":
        "Contrôles de lecture modernes (ModernZ)",

    "Posters are now sharper (sixel) — switched back to automatic. "
    "Settings → Show Posters to change it.":
        "Les affiches sont plus nettes (sixel) — repassé en automatique. "
        "Réglages → Affiches pour changer.",

    "Icons switched to emoji: your terminal font is not a Nerd Font, so Nerd icons would not display.":
        "Icônes repassées en emoji : la police de ton terminal n'est pas une Nerd Font, les icônes Nerd ne s'afficheraient pas.",
    "Terminal font:": "Police du terminal :",
    "To use crisp icons: set your terminal font to 'CaskaydiaCove Nerd Font Mono', then Settings → Icon Style → nerd.":
        "Pour des icônes nettes : configure la police de ton terminal sur « CaskaydiaCove Nerd Font Mono », puis Réglages → Style d'icônes → nerd.",
    "Posters restored: this terminal cannot display sixel, so posters now use Unicode blocks.":
        "Affiches restaurées : ce terminal ne peut pas afficher le sixel, les affiches utilisent donc des blocs Unicode.",
    "For photo-sharp posters, use kitty, WezTerm, Konsole or foot.":
        "Pour des affiches nettes comme des photos, utilise kitty, WezTerm, Konsole ou foot.",
    "This terminal cannot display sixel — posters will use Unicode blocks. In a sixel-capable terminal (kitty, WezTerm, Konsole, foot) they switch automatically.":
        "Ce terminal ne peut pas afficher le sixel — les affiches utiliseront des blocs Unicode. Dans un terminal compatible sixel (kitty, WezTerm, Konsole, foot), elles basculent automatiquement.",
    "Nerd icons need the terminal's own font to be a Nerd Font — otherwise they show as boxes.":
        "Les icônes Nerd exigent que la police du terminal soit une Nerd Font — sinon elles apparaissent en carrés.",
    "Set the terminal font to 'CaskaydiaCove Nerd Font Mono' for the glyphs to render.":
        "Configure la police du terminal sur « CaskaydiaCove Nerd Font Mono » pour que les glyphes s'affichent.",

    # ── Home menu ────────────────────────────────────────────────
    "FreeFlix CLI - Home": "FreeFlix CLI — Accueil",
    "anime · manga · movies · series": "anime · manga · films · séries",
    "Detected image protocol": "Protocole d'image détecté",
    "No match — try another search": "Aucun résultat — essaie une autre recherche",
    "What would you like to do?": "Que veux-tu faire ?",
    "▶ Continue from AniList": "▶ Continuer depuis AniList",
    "▶ Download + Watch": "▶ Télécharger + Regarder",
    "⬇ Download": "⬇ Télécharger",
    "📜 My History": "📜 Mon historique",
    "📁 My Downloads": "📁 Mes téléchargements",
    "📊 My Stats": "📊 Mes stats",
    "📊 My Stats:": "📊 Mes stats",
    # ── Theme ──
    "Theme": "Thème",
    "Select theme:": "Choisis un thème :",
    "Theme set to:": "Thème défini sur :",
    # ── Stats dashboard ──
    "Viewing statistics": "Statistiques de visionnage",
    "No viewing history yet — watch something first!":
        "Aucun historique pour l'instant — regarde quelque chose d'abord !",
    "Total watched": "Total regardé",
    "Today": "Aujourd'hui",
    "This week": "Cette semaine",
    "This month": "Ce mois",
    "Day streak": "Jours d'affilée",
    "By source": "Par source",
    "Favorite genres": "Genres favoris",
    "Most watched": "Les plus regardés",
    "🌍 Browse Providers": "🌍 Parcourir les sources",
    "⚙ Settings (AniList)": "⚙ Paramètres",
    "❌ Exit": "❌ Quitter",
    "Select a Provider:": "Choisis une source :",
    "Goodbye!": "Au revoir !",

    # ── Common navigation ───────────────────────────────────────
    "← Back": "← Retour",
    "← Cancel": "← Annuler",
    "Cancel": "Annuler",
    "Esc Esc to cancel": "Échap Échap pour annuler",
    "ImageMagick is missing — posters need it (sudo dnf install ImageMagick).":
        "ImageMagick manque — il est requis pour les affiches "
        "(sudo dnf install ImageMagick).",
    "Sixel support": "Support sixel",
    "auto (sixel, else chafa blocks)": "auto (sixel, sinon blocs chafa)",
    "sixel (sharp photo quality)": "sixel (qualité photo nette)",
    "chafa (Unicode blocks, works everywhere)":
        "chafa (blocs Unicode, fonctionne partout)",
    "No poster renderer installed — install ImageMagick (sixel) or chafa (blocks).":
        "Aucun moteur de pochettes installé — installe ImageMagick (sixel) "
        "ou chafa (blocs).",
    "chafa is not installed — the blocks fallback is unavailable.":
        "chafa n’est pas installé — le repli en blocs est indisponible.",
    "not detected": "non détecté",
    "off (no posters)": "désactivé (aucune affiche)",
    "Back": "Retour",
    "Yes": "Oui",
    "No": "Non",
    "OK": "OK",
    "select text with the mouse": "sélectionner du texte à la souris",
    "Install it now?": "L'installer maintenant ?",

    # ── History ─────────────────────────────────────────────────
    "No history found.": "Aucun historique trouvé.",
    "Select an entry to resume or delete:": "Choisis une entrée à reprendre ou à supprimer :",
    "Action:": "Action :",
    "▶ Resume": "▶ Reprendre",
    "❌ Delete": "❌ Supprimer",
    "Entry deleted.": "Entrée supprimée.",

    # ── Downloads browser ───────────────────────────────────────
    "Select a file to play:": "Choisis un fichier à lire :",

    # ── Provider flows ──────────────────────────────────────────
    "🎌 Anime-Sama": "🎌 Anime-Sama",
    "Search query (or 'exit' to back)": "Recherche (ou « exit » pour revenir)",
    "📺 Search Results:": "📺 Résultats de recherche :",
    "Search Results:": "Résultats de recherche :",
    "Select Match:": "Choisis un résultat :",
    "Select AniList Match:": "Choisis le résultat AniList :",
    "Sources": "Sources",
    "Anime / Manga": "Anime / Manga",
    "Movies & Series": "Films & Séries",
    "Other": "Autres",
    "Select Season:": "Choisis la saison :",
    "Select Episode:": "Choisis l'épisode :",
    "Season number": "Numéro de saison",
    "Episode number": "Numéro d'épisode",
    "Season": "Saison",
    "Loading seasons…": "Chargement des saisons…",
    "📺 Select Season:": "📺 Choisis la saison :",
    "🌍 Select Language:": "🌍 Choisis la langue :",
    "📺 Select Episode:": "📺 Choisis l'épisode :",
    "🎮 Select video player:": "🎮 Choisis le lecteur :",
    "📺 Choisis la qualité :": "📺 Choisis la qualité :",
    "Auto (best)": "Auto (meilleure)",
    "This source is Cloudflare-protected and can't be played from the terminal.":
        "Cette source est protégée par Cloudflare et ne peut pas être lue depuis le terminal.",
    "→ Pick ANOTHER source from the list (e.g. Vidlink, another server), or try again later.":
        "→ Choisis une AUTRE source dans la liste (ex: Vidlink, un autre serveur), ou réessaie plus tard.",
    "🎮 Select Player:": "🎮 Choisis le lecteur :",
    "Select Player:": "Choisis le lecteur :",
    "Select video player:": "Choisis le lecteur vidéo :",
    "Nyaa.si Torrents": "Torrents Nyaa.si",
    "No results found.": "Aucun résultat trouvé.",
    "result(s) found": "résultat(s) trouvé(s)",
    "Show more": "Afficher la suite",
    "7d": "7J",
    "Days": "Jours",
    "Start watching": "Commencer à regarder",
    "Follow this anime": "Suivre cet anime",
    "Unfollow this anime": "Ne plus suivre cet anime",
    "Now following:": "Tu suis maintenant :",
    "No longer following:": "Tu ne suis plus :",
    "New episodes will appear in New releases.":
        "Les nouveaux épisodes apparaîtront dans Nouveautés.",
    "Load the next page": "Charger la page suivante",
    "No more results.": "Plus de résultats.",
    "No seasons found.": "Aucune saison trouvée.",
    "No episodes found.": "Aucun épisode trouvé.",
    "No players found for this episode.": "Aucun lecteur trouvé pour cet épisode.",
    "No supported players found.": "Aucun lecteur supporté.",
    "No player could be verified — trying anyway.": "Aucun lecteur n'a pu être vérifié — on essaie quand même.",
    "Mark which episode as watched?": "Marquer quel épisode comme vu ?",
    "✓ Mark an episode as watched (no play)": "✓ Marquer un épisode comme vu (sans le lire)",
    "Download ALL episodes": "Télécharger TOUS les épisodes",
    "Download": "Télécharger",
    "Select episodes to download:": "Choisis les épisodes à télécharger :",
    "already downloaded": "déjà téléchargé",
    "Interrupted downloads": "Téléchargements interrompus",
    "interrupted": "interrompu",
    "Resume download": "Reprendre le téléchargement",
    "Delete partial": "Supprimer le partiel",
    "Download completed.": "Téléchargement terminé.",
    "Batch complete": "Téléchargement terminé",
    "No progress for 15 minutes — batch stopped. "
    "Check your connection and retry.":
        "Aucune progression pendant 15 minutes — lot arrêté. "
        "Vérifie ta connexion et réessaie.",
    "Episode": "Épisode",
    "Status": "Statut",
    "Could not resume — the stream link may have expired; "
    "re-download it from the source.":
        "Reprise impossible — le lien a peut-être expiré ; "
        "relance-le depuis la source.",
    "Partial deleted.": "Partiel supprimé.",
    "selected": "sélectionné(s)",
    "Space: select": "Espace : sélectionner",
    "a: all": "a : tout",
    "Enter: confirm": "Entrée : valider",
    "Esc: back": "Échap : retour",
    # ── 1.8 : status bar + '?' help overlay + breadcrumbs ──
    "Enter: select": "Entrée : choisir",
    "?: help": "? : aide",
    "/: filter": "/ : filtrer",
    "type to filter": "tape pour filtrer",
    "Esc: clear": "Échap : effacer",
    "Help": "Aide",
    "Keyboard shortcuts": "Raccourcis clavier",
    "navigate": "naviguer",
    "select": "choisir",
    "go back / cancel": "retour / annuler",
    "toggle episode (multi-select)": "cocher un épisode (multi-sélection)",
    "select all (multi-select)": "tout sélectionner (multi-sélection)",
    "cancel a running download": "annuler un téléchargement en cours",
    "quit FreeFlix CLI": "quitter FreeFlix CLI",
    "show / hide this help": "afficher / masquer cette aide",
    "In the player (mpv)": "Dans le lecteur (mpv)",
    "Anime4K quality (max / light)": "qualité Anime4K (max / légère)",
    "Anime4K off": "Anime4K désactivé",
    "close the player": "fermer le lecteur",
    "Home": "Accueil",
    # Downloads manager (1.8.3)
    "Downloads manager": "Gestionnaire de téléchargements",
    "Total size": "Taille totale",
    "Disk": "Disque",
    "free": "libres",
    "Play": "Lire",
    "Delete": "Supprimer",
    "Deleted.": "Supprimé.",
    # Settings categories + themes (1.8.3)
    "Playback": "Lecture",
    "Downloads": "Téléchargements",
    "Appearance": "Apparence",
    "Accounts": "Comptes",
    "Choose a theme": "Choisir un thème",
    "Custom accent colour": "Couleur d'accent personnalisée",
    "none": "aucune",
    "Reset accent": "Réinitialiser l'accent",
    "Apply": "Appliquer",
    "Apply this theme?": "Appliquer ce thème ?",
    "Apply this accent?": "Appliquer cet accent ?",
    "Accent colour (hex like #bd93f9 or a name), blank to cancel":
        "Couleur d'accent (hex ex. #bd93f9 ou un nom), vide pour annuler",
    "Accent updated.": "Accent mis à jour.",
    "Accent reset.": "Accent réinitialisé.",
    # Search history + new releases (1.8.3)
    "New releases": "Nouveautés",
    "Checking for new releases...": "Recherche des nouveautés…",
    "No new releases right now.": "Aucune nouveauté pour le moment.",
    "Recent searches": "Recherches récentes",
    "↑/↓ recall · type to search": "↑/↓ rappeler · tape pour chercher",
    # Home dashboard (1.8.2)
    "Good night": "Bonne nuit",
    "Good morning": "Bonjour",
    "Good afternoon": "Bon après-midi",
    "Good evening": "Bonsoir",
    "Streak": "Jours d'affilée",
    "In progress": "En cours",
    "Continue watching": "Reprendre",
    "Nothing watched yet — pick a source below to start!":
        "Rien de vu pour l'instant — choisis une source ci-dessous pour commencer !",
    # Source descriptions (menu)
    "Anime and animated movies": "Animes & films d'animation",
    "Anime VF/VOSTFR": "Anime VF/VOSTFR",
    "VO and Subtitles": "VO & sous-titres",
    "Torrents — high-quality anime releases": "Torrents — releases anime HD",
    "Series and movies": "Séries & films",
    # Startup splash
    "Starting up…": "Démarrage…",
    "Loading providers…": "Chargement des sources…",
    "Preparing the library…": "Préparation de la bibliothèque…",
    "Ready": "Prêt",
    # In-flow messages (Anime-Sama & shared)
    "season(s)": "saison(s)",
    "season": "saison",
    "seasons": "saisons",
    "episode": "épisode",
    "episodes": "épisodes",
    "No matches found on AniList.": "Aucune correspondance sur AniList.",
    "Failed to update AniList.": "Échec de la mise à jour AniList.",
    "The source may be down or rate-limiting — try again in a moment.":
        "La source est peut-être hors ligne ou vous limite — réessayez dans un instant.",
    "No players found.": "Aucun lecteur trouvé.",
    # ── 1.8 : previously-untranslated prompts across handlers ──
    "Select Type:": "Choisis le type :",
    "Movie": "Film",
    "Series": "Série",
    "Enter Movie title": "Titre du film",
    "Enter Series title": "Titre de la série",
    "Enter season number": "Saisis le numéro de saison",
    "Enter episode number": "Saisis le numéro d'épisode",
    "Manual Input": "Saisie manuelle",
    "Select Episode": "Choisis l'épisode",
    "Search subtitles in": "Chercher des sous-titres en",
    "Enter IMDB ID (e.g. tt0388629, leave blank to skip subtitles)":
        "Saisis l'ID IMDB (ex. tt0388629, vide pour ignorer)",
    "Skip Subtitles": "Ignorer les sous-titres",
    "Try to play anyway": "Essayer de lire quand même",
    "Play Next Episode": "Lire l'épisode suivant",
    "Searching for streams… (this may take a moment)":
        "Recherche des flux… (ça peut prendre un moment)",
    "No supported streams found.": "Aucun flux compatible trouvé.",
    "Select Stream:": "Choisis le flux :",
    "Search nyaa.si (e.g. 'Naruto 1080p'), or 'exit'":
        "Recherche nyaa.si (ex. « Naruto 1080p »), ou « exit »",
    "Pick a torrent:": "Choisis un torrent :",
    "Select Anime to Continue:": "Choisis l'anime à continuer :",
    "Try Manual Search": "Essayer une recherche manuelle",
    "Enter search query": "Saisis la recherche",
    "Select the matching result:": "Choisis le bon résultat :",
    "Play next:": "Lire la suite :",
    "Resume": "Reprendre",
    "Browse Seasons": "Parcourir les saisons",
    "Browse Episodes": "Parcourir les épisodes",
    "Found saved progress for": "Progression trouvée pour",
    "Link to AniList for auto-tracking?": "Lier à AniList pour le suivi auto ?",
    "Switch AniList mapping to sequel": "Basculer le suivi AniList vers la suite",
    "Watch again/Resume": "Revoir / Reprendre",
    "Analyzing available qualities…": "Analyse des qualités disponibles…",
    "Estimating episode size…": "Estimation de la taille par épisode…",
    "Select quality for batch download:": "Choisis la qualité pour le téléchargement complet :",
    "Marked as watched.": "Marqué comme vu.",
    "Play next episode:": "Lire l'épisode suivant :",
    "Continue": "Continuer",
    "Watch again": "Revoir",
    "No next episode": "Pas d'épisode suivant",
    "No next episode found.": "Pas d'épisode suivant trouvé.",

    # ── Settings ────────────────────────────────────────────────
    "Settings": "Paramètres",
    "Select Setting:": "Choisis un paramètre :",
    "Update AniList Token": "Modifier le jeton AniList",
    "Update Language": "Modifier la langue",
    "Update Anime Language": "Modifier la langue des animes",
    "Languages": "Langues",
    "Show Posters": "Afficher les pochettes",
    "recommended": "recommandé",
    "offline": "hors ligne",
    "Clear HTTP cache": "Vider le cache HTTP",
    "HTTP cache cleared": "Cache HTTP vidé",
    "empty": "vide",
    "Buffer far ahead (disk cache)": "Bufferiser loin devant (cache disque)",
    "Aggressive disk cache:": "Cache disque agressif :",
    "yes": "oui",
    "no": "non",
    "auto in": "auto dans",
    "Next episode": "Épisode suivant",
    "This player is dead, trying the next one:":
        "Ce lecteur est mort, essai du suivant :",
    "Under proot, Android's 'am' can't launch apps. Run FreeFlix CLI directly in Termux.":
        "Sous proot, l’« am » d’Android ne peut pas lancer d’application. "
        "Lance FreeFlix CLI directement dans Termux.",
    "No Android player found — install mpv-android (F-Droid).":
        "Aucun lecteur Android trouvé — installe mpv-android (F-Droid).",
    "Could not launch the Android player.": "Impossible de lancer le lecteur Android.",
    "Under proot, Android's 'am' can't launch apps. Run FreeFlix CLI directly in Termux (pip install curl_cffi --pre), or use Termux:X11 + mpv.":
        "Sous proot, le 'am' d'Android ne peut pas lancer d'apps. Lance FreeFlix CLI directement dans Termux (pip install curl_cffi --pre), ou utilise Termux:X11 + mpv.",
    "Playing in": "Lecture dans",
    "Press Enter when the episode is finished": "Appuie sur Entrée quand l'épisode est terminé",
    "source unreachable": "source injoignable",
    "The site is down or your network/ISP is blocking it. Try again later, or another source.":
        "Le site est hors ligne ou ton réseau/FAI le bloque. Réessaie plus tard, ou une autre source.",
    "Tip: a VPN or the Cloudflare/FlareSolverr settings can help.":
        "Astuce : un VPN ou les réglages Cloudflare/FlareSolverr peuvent aider.",
    "Something went wrong with this source.": "Un problème est survenu avec cette source.",
    "Install yt-dlp + ffmpeg + aria2 + ImageMagick (package manager)":
        "Installer yt-dlp + ffmpeg + aria2 + ImageMagick (gestionnaire de paquets)",
    "Guide you to install mpv-android for playback":
        "Te guider pour installer mpv-android (lecture vidéo)",
    "To play videos, install mpv-android (F-Droid):":
        "Pour lire les vidéos, installe mpv-android (F-Droid) :",
    "Then grant storage so downloads land in /sdcard/Download:":
        "Puis autorise le stockage pour que les téléchargements aillent dans /sdcard/Download :",
    "Heads-up : you're in proot. Android playback needs Termux — run FreeFlix CLI directly in Termux (pip install curl_cffi --pre), or set up Termux:X11 + mpv.":
        "Attention : tu es sous proot. La lecture Android nécessite Termux — lance FreeFlix CLI directement dans Termux (pip install curl_cffi --pre), ou configure Termux:X11 + mpv.",
    "Icon Style": "Style d'icônes",
    "Cloudflare token": "Token Cloudflare",
    "Data used": "Données consommées",
    "Download subtitles": "Télécharger les sous-titres",
    "Subtitle download:": "Téléchargement des sous-titres :",
    "Search for subtitles?": "Chercher des sous-titres ?",
    "Searching for subtitles…": "Recherche de sous-titres…",
    "No subtitles found.": "Aucun sous-titre trouvé.",
    "Could not find subtitles for this title.": "Impossible de trouver des sous-titres pour ce titre.",
    "Select Subtitle:": "Choisis le sous-titre :",
    "Selected subtitle from:": "Sous-titre choisi depuis :",
    "None": "Aucun",
    "Analyzing players (resolutions, bitrate)…": "Analyse des lecteurs (résolutions, débit)…",
    "Analyze players (resolutions/bitrate)": "Analyser les lecteurs (résolutions/débit)",
    "Reduce motion": "Réduire les animations",
    "Reduce motion:": "Animations réduites :",
    "Player analysis:": "Analyse des lecteurs :",
    "If a source is Cloudflare-blocked, pass the check in your browser,": "Si une source est bloquée par Cloudflare, passe le test dans ton navigateur,",
    "then paste the 'cf_clearance' cookie value + your User-Agent here.": "puis colle ici la valeur du cookie 'cf_clearance' + ton User-Agent.",
    "(cf_clearance is tied to your IP + User-Agent — both must match.)": "(cf_clearance est lié à ton IP + User-Agent — les deux doivent correspondre.)",
    "Other host…": "Autre site…",
    "Clear all tokens": "Effacer tous les tokens",
    "Which source?": "Quelle source ?",
    "Host (e.g. coflix.cymru)": "Site (ex. coflix.cymru)",
    "Paste cf_clearance cookie value": "Colle la valeur du cookie cf_clearance",
    "Paste your browser User-Agent (recommended)": "Colle ton User-Agent de navigateur (recommandé)",
    "All Cloudflare tokens cleared.": "Tous les tokens Cloudflare effacés.",
    "Cloudflare token saved for": "Token Cloudflare enregistré pour",
    "Auto-solver (FlareSolverr)": "Solveur auto (FlareSolverr)",
    "Set a network proxy (blocked ISP)":
        "Définir un proxy réseau (FAI bloqué)",
    "Route FreeFlix CLI's requests through a proxy. Empty = system default.":
        "Faire passer les requêtes de FreeFlix CLI par un proxy. Vide = réglage "
        "système.",
    "Useful when a source blocks your network (Match: 'you have been blocked').":
        "Utile quand une source bloque ton réseau (Match : « you have been "
        "blocked »).",
    "Proxy URL [http://host:port]": "URL du proxy [http://hôte:port]",
    "Network proxy updated.": "Proxy réseau mis à jour.",
    "Set FlareSolverr URL (auto-solve)": "Définir l'URL FlareSolverr (résolution auto)",
    "FlareSolverr auto-solves Cloudflare. Leave empty to disable.": "FlareSolverr résout Cloudflare automatiquement. Laisse vide pour désactiver.",
    "FlareSolverr URL [http://localhost:8191]": "URL FlareSolverr [http://localhost:8191]",
    "FlareSolverr URL updated.": "URL FlareSolverr mise à jour.",
    "My History": "Mon historique",
    "My Downloads": "Mes téléchargements",
    "My Stats": "Mes stats",
    "Browse Providers": "Parcourir les sources",
    "Settings (AniList)": "Paramètres",
    "Exit": "Quitter",
    "Continue from AniList": "Continuer depuis AniList",
    "Icon Style:": "Style d'icônes :",
    "Nerd Font needs a Nerd Font selected in your terminal.": "Le mode Nerd Font nécessite une Nerd Font sélectionnée dans ton terminal.",
    "Restart FreeFlix CLI to apply icons everywhere.": "Redémarre FreeFlix CLI pour appliquer les icônes partout.",
    "Anime language:": "Langue des animes :",
    "Anime language updated to:": "Langue des animes mise à jour vers :",
    "Choose default Player": "Choisir le lecteur par défaut",
    "Download Quality": "Qualité de téléchargement",
    "OpenSubtitles API Key": "Clé API OpenSubtitles",
    "Parallel Downloads": "Téléchargements parallèles",
    "Daily New-Episode Notifications": "Notifications quotidiennes",
    "Select Language:": "Choisis la langue :",
    "Select default player:": "Choisis le lecteur par défaut :",
    # Player method display names (mpv/vlc keep their proper names)
    "download": "télécharger",
    "manual": "manuel",
    "browser": "navigateur",
    "Select download quality:": "Choisis la qualité :",
    "Enter new AniList Token": "Saisis le nouveau jeton AniList (pas le Secret du client)",
    "This looks like the API Client SECRET, not a user token. Open the AniList authorize page and copy the token from the URL.":
        "On dirait le SECRET du client API, pas un jeton utilisateur. Ouvre la page d'autorisation AniList et copie le jeton depuis l'URL.",
    "AniList → Settings → Developer → Create client (use the authorize link).":
        "AniList → Settings → Developer → Create client, puis ouvre le lien authorize.",
    "Enter OpenSubtitles API key": "Saisis la clé API OpenSubtitles",
    "Token saved.": "Jeton enregistré.",
    "Change token": "Modifier le jeton",
    "Remove AniList": "Retirer AniList",
    "AniList account:": "Compte AniList :",
    "AniList removed.": "AniList retiré.",
    "OpenSubtitles key saved.": "Clé OpenSubtitles enregistrée.",
    "Max parallel downloads:": "Téléchargements parallèles max :",
    "Disable daily notifications?": "Désactiver les notifications quotidiennes ?",
    "Enable daily notifications?": "Activer les notifications quotidiennes ?",
    "Notifications enabled (runs daily).": "Notifications activées (exécution quotidienne).",
    "Notifications disabled.": "Notifications désactivées.",
    "Failed to disable notifications.": "Échec de désactivation des notifications.",
    "Language updated to:": "Langue mise à jour vers :",
    "Player updated to:": "Lecteur mis à jour vers :",
    "Download quality set to:": "Qualité de téléchargement :",
    "Parallel downloads set to": "Téléchargements parallèles :",
    "Nvidia offload:": "Offload Nvidia :",
    "Nvidia GPU offload": "Offload GPU Nvidia",
    "Nvidia GPU offload:": "Offload GPU Nvidia :",
    "On laptops with Intel/AMD iGPU + Nvidia dGPU, route":
        "Sur laptops avec iGPU Intel/AMD + dGPU Nvidia, on route",
    "mpv to the Nvidia card for far better Anime4K perf.":
        "mpv vers la carte Nvidia pour de bien meilleurs FPS sur Anime4K.",

    # ── Playback feedback ───────────────────────────────────────
    "Try another server/player": "Essayer un autre serveur/lecteur",
    "← Back to main menu": "← Retour au menu principal",
    "The player failed. What would you like to do?": "Le lecteur a échoué. Que veux-tu faire ?",
    "The download failed. What would you like to do?": "Le téléchargement a échoué. Que veux-tu faire ?",
    "Try another player": "Essayer un autre lecteur",
    "Retry with same player": "Réessayer le même lecteur",
    "Try another player/backend": "Essayer un autre lecteur/backend",
    "Retry download": "Réessayer le téléchargement",

    # ── Resume / continue-watching banner ───────────────────────
    "▶ Resume:": "▶ Reprendre :",

    # ── About panel ─────────────────────────────────────────────
    "About": "À propos",
    "Watch movies, series and anime from your terminal.\n":
        "Films, séries et anime directement depuis ton terminal.\n",
    "License": "Licence",
    "Author": "Auteur",
    "Based on": "Basé sur",
    "by": "par",
    "Anime4K shaders by": "Shaders Anime4K par",

    # ── Update notifier ─────────────────────────────────────────
    "A new version of FreeFlix CLI is available!": "Une nouvelle version de FreeFlix CLI est dispo !",
    "Update available": "Mise à jour disponible",
    "Installed": "Installée",
    "Latest": "Dernière",
    "Upgrade with": "Mets à jour avec",
    "run the daily new-episode scan (used by the scheduler)":
        "lance le scan quotidien des nouveaux épisodes (utilisé par le planificateur)",

    # ── Misc ────────────────────────────────────────────────────
    "Resuming": "Reprise de",
    "Loading": "Chargement",
    "Searching for": "Recherche de",
    "First Launch Setup": "Configuration initiale",
    "Please select your preferred language.": "Choisis ta langue préférée.",
    "This will filter available providers and set default subtitle languages.":
        "Elle filtrera les sources disponibles et définira la langue des sous-titres par défaut.",
    "Language set to:": "Langue définie sur :",
    "Choice:": "Choix :",
    # ── 1.9.0 : messages restants (print_*, spinners, assistant) ──
    "Aborted.": "Annulé.",
    "All required tools are installed.": "Tous les outils requis sont installés.",
    "Analyzing streams (resolutions, bitrate)…": "Analyse des flux (résolutions, débit)…",
    "AniList updated!": "AniList mis à jour !",
    "Apple Silicon has a single unified GPU — no offload needed.":
        "Apple Silicon a un seul GPU unifié — aucun offload nécessaire.",
    "Browser tab closed or playback stopped.": "Onglet du navigateur fermé ou lecture arrêtée.",
    "CaskaydiaCove Nerd Font not found on this system.":
        "Police CaskaydiaCove Nerd introuvable sur ce système.",
    "Close ALL Windows Terminal windows and reopen one.":
        "Fermez TOUTES les fenêtres Windows Terminal puis rouvrez-en une.",
    "Could not find Windows fonts directory": "Impossible de trouver le dossier des polices Windows",
    "Could not load": "Chargement impossible",
    "Could not resolve stream URL.": "Impossible de résoudre l'URL du flux.",
    "Could not update AniList.": "Impossible de mettre à jour AniList.",
    "Downloading CaskaydiaCove Nerd Font…": "Téléchargement de la police CaskaydiaCove Nerd…",
    "Downloading subtitle file for compatibility...":
        "Téléchargement du fichier de sous-titres pour compatibilité…",
    "Expected a Movie but got something else.": "Un film était attendu, mais autre chose a été reçu.",
    "Failed to enable. Make sure systemd --user works and notify-send is installed":
        "Activation échouée. Vérifie que systemd --user fonctionne et que notify-send est installé",
    "Failed to extract raw stream from player.": "Échec de l'extraction du flux brut depuis le lecteur.",
    "Fetching metadata…": "Récupération des métadonnées…",
    "Fetching your watching list from AniList...": "Récupération de ta liste « en cours » depuis AniList…",
    "FlareSolverr URL [http://127.0.0.1:8191]": "URL FlareSolverr [http://127.0.0.1:8191]",
    "FlareSolverr already running on :8191": "FlareSolverr tourne déjà sur :8191",
    "FlareSolverr auto-solves Cloudflare challenges (optional, ~1 GB image).":
        "FlareSolverr résout automatiquement les défis Cloudflare (optionnel, image ~1 Go).",
    "FlareSolverr is up on http://127.0.0.1:8191": "FlareSolverr est actif sur http://127.0.0.1:8191",
    "FlareSolverr started — it may need a moment to be ready.":
        "FlareSolverr démarré — il peut lui falloir un instant pour être prêt.",
    "French-Stream may be unreachable or blocking the request.":
        "French-Stream est peut-être injoignable ou bloque la requête.",
    "French-Stream is blocking requests (anti-robot). "
    "Wait a few seconds and try again.":
        "French-Stream bloque les requêtes (anti-robot). "
        "Attends quelques secondes puis réessaie.",
    "Homebrew not found — install it first: https://brew.sh":
        "Homebrew introuvable — installe-le d'abord : https://brew.sh",
    "Icons not showing as crisp glyphs on Windows?":
        "Les icônes ne s'affichent pas en glyphes nets sur Windows ?",
    "Installing CaskaydiaCove Nerd Font via Homebrew…":
        "Installation de la police CaskaydiaCove Nerd via Homebrew…",
    "Invalid AniList token.": "Jeton AniList invalide.",
    "Launching [bold cyan]Browser[/bold cyan] Player...":
        "Lancement du lecteur [bold cyan]Navigateur[/bold cyan]…",
    "Local progress saved.": "Progression locale enregistrée.",
    "No Docker/Podman found. Podman is the easiest (rootless).":
        "Aucun Docker/Podman trouvé. Podman est le plus simple (sans root).",
    "No OpenSubtitles match found.": "Aucune correspondance OpenSubtitles trouvée.",
    "No anime currently watching found on AniList.":
        "Aucun anime « en cours » trouvé sur AniList.",
    "No container runtime available — FlareSolverr skipped.":
        "Aucun moteur de conteneurs disponible — FlareSolverr ignoré.",
    "No downloads yet": "Aucun téléchargement pour l'instant",
    "No episodes found in season.": "Aucun épisode trouvé dans la saison.",
    "No local player found (tried mpv, vlc). Install one with: sudo dnf install mpv":
        "Aucun lecteur local trouvé (mpv, vlc testés). Installe-en un avec : sudo dnf install mpv",
    "No local player found (tried mpv, vlc).":
        "Aucun lecteur local trouvé (mpv, vlc testés).",
    "Install it with:": "Installe-le avec :",
    "DASH streams require mpv. Choose mpv (recommended) or another source.":
        "Les flux DASH nécessitent mpv. Choisis mpv (recommandé) ou une autre source.",
    "No results found on Anime-Sama.": "Aucun résultat trouvé sur Anime-Sama.",
    "No results.": "Aucun résultat.",
    "Playback completed successfully!": "Lecture terminée avec succès !",
    "Playback failed or was cancelled.": "La lecture a échoué ou a été annulée.",
    "Please configure your AniList token in Settings > AniList first.":
        "Configure d'abord ton jeton AniList dans Réglages > AniList.",
    "Preparing episodes for download…": "Préparation des épisodes pour le téléchargement…",
    "Proxy server not initialized.": "Serveur proxy non initialisé.",
    "Register at https://www.opensubtitles.com/en/consumers":
        "Inscris-toi sur https://www.opensubtitles.com/en/consumers",
    "Run the installer:  ./scripts/install-mac.sh":
        "Lance l'installateur :  ./scripts/install-mac.sh",
    "Run the installer:  ./scripts/install.sh":
        "Lance l'installateur :  ./scripts/install.sh",
    "Run this (re-runnable — installs only what's missing):":
        "Lance ceci (ré-exécutable — installe seulement ce qui manque) :",
    "Searching for streams…": "Recherche des flux…",
    "Show Posters:": "Afficher les pochettes :",
    "Some required tools are still missing:": "Certains outils requis manquent encore :",
    "Still no results found.": "Toujours aucun résultat.",
    "Subtitles downloaded locally.": "Sous-titres téléchargés localement.",
    "TMDB ID not found in Cinemeta, some sources might degrade.":
        "ID TMDB introuvable dans Cinemeta, certaines sources peuvent se dégrader.",
    "This installs a systemd --user timer that runs once a day":
        "Ceci installe un minuteur systemd --user qui s'exécute une fois par jour",
    "This will :": "Ceci va :",
    'Use the "download" option from a video to start.':
        'Utilise l\'option « download » d\'une vidéo pour commencer.',
    "VLC not found. Please install it or add it to your PATH.":
        "VLC introuvable. Installe-le ou ajoute-le à ton PATH.",
    "Windows handles GPU selection natively — no PRIME wrappers":
        "Windows gère la sélection du GPU nativement — pas de wrappers PRIME",
    "activity (Energy Saver). No manual action required.":
        "activité (Économiseur d'énergie). Aucune action manuelle requise.",
    "and uses notify-send to alert you about new episodes.":
        "et utilise notify-send pour t'avertir des nouveaux épisodes.",
    "aria2c not found, falling back to yt-dlp.":
        "aria2c introuvable, repli sur yt-dlp.",
    "chafa already installed — anime posters enabled":
        "chafa déjà installé — pochettes d'anime activées",
    "chafa draws anime cover art inside the terminal (optional).":
        "chafa affiche les pochettes d'anime dans le terminal (optionnel).",
    "chafa is not installed — posters will not show until you install it:":
        "chafa n'est pas installé — les pochettes ne s'afficheront pas tant qu'il n'est pas installé :",
    "ImageMagick is not installed — posters won't show until you install it (e.g. sudo dnf install ImageMagick).":
        "ImageMagick n'est pas installé — les pochettes ne s'afficheront pas tant qu'il n'est pas installé (ex. sudo dnf install ImageMagick).",
    "macOS Apple Silicon detected": "macOS Apple Silicon détecté",
    "macOS Intel detected": "macOS Intel détecté",
    "macOS auto-selects between iGPU and dGPU based on app":
        "macOS choisit automatiquement entre iGPU et dGPU selon l'app",
    "needed. To force mpv to use the dGPU, do this ONCE :":
        "nécessaire. Pour forcer mpv à utiliser le dGPU, fais ceci UNE fois :",
    "skipping": "ignoré",
    "then open a NEW Windows Terminal and run:  freeflix":
        "puis ouvre un NOUVEAU Windows Terminal et lance :  freeflix",
    "to get a free API key, then paste it here.":
        "pour obtenir une clé API gratuite, puis colle-la ici.",
    "This installs a daily scheduled task (09:00)":
        "Ceci installe une tâche planifiée quotidienne (09h00)",
    "and shows a Windows notification about new episodes.":
        "et affiche une notification Windows pour les nouveaux épisodes.",
    "Failed to enable. Make sure Task Scheduler is available.":
        "Activation échouée. Vérifie que le Planificateur de tâches est disponible.",

    "     cmd.exe window — legacy console can't draw the glyphs.": "     fenêtre cmd.exe — l'ancienne console ne sait pas dessiner les glyphes.",
    '  1. Install tuned mpv.conf + input.conf + position-resume hook': '  1. Installe mpv.conf + input.conf optimisés + hook de reprise',
    "  1. Use 'Windows Terminal' (Store / winget), NOT the old": "  1. Utilise « Windows Terminal » (Store / winget), PAS l'ancien",
    '  2. Download Anime4K shaders (Mode A_S + A_VL, ~290 KB)': '  2. Télécharge les shaders Anime4K (Mode A_S + A_VL, ~290 Ko)',
    '  3. Install the Nerd Font + ImageMagick (crisp icons & posters)': '  3. Installe la Nerd Font + ImageMagick (icônes nettes & pochettes)',
    '  4. Offer to set up FlareSolverr (auto-solve Cloudflare, optional)': '  4. Propose de configurer FlareSolverr (résout Cloudflare tout seul, optionnel)',
    '(BitTorrent — speed depends on seeders ; press Ctrl-C to abort)': '(BitTorrent — la vitesse dépend des seeders ; Ctrl-C pour annuler)',
    '(Close the player to stop the download ; progress is kept and resumable)': '(Ferme le lecteur pour arrêter le téléchargement ; la progression est gardée et reprenable)',
    '(Emoji icons are the default and work out of the box.)': '(Les icônes emoji sont le défaut et marchent directement.)',
    '(Re-select the same torrent later to resume an interrupted download)': '(Re-choisis le même torrent plus tard pour reprendre un téléchargement interrompu)',
    '(or Docker Desktop), then re-run `freeflix --setup`.': '(ou Docker Desktop), puis relance `freeflix --setup`.',
    '1 (sequential)': '1 (séquentiel)',
    '1080p max': '1080p max',
    '480p max': '480p max',
    '720p max': '720p max',
    'An unexpected error occurred:': 'Une erreur inattendue est survenue :',
    'Android setup complete. Launching FreeFlix CLI…': 'Installation Android terminée. Lancement de FreeFlix CLI…',
    'AniList API Error:': 'Erreur API AniList :',
    'AniList updated to episode': "AniList mis à jour à l'épisode",
    'Anime posters (ImageMagick + sixel)…': "Pochettes d'anime (ImageMagick + sixel)…",
    'Anime posters need ImageMagick': "Les pochettes d'anime ont besoin d'ImageMagick",
    'Auto IMDB search failed:': 'Échec de la recherche IMDB auto :',
    'Auto-install failed:': 'Installation auto échouée :',
    'Batch Download': 'Téléchargement groupé',
    'Browse': 'Parcourir',
    'Cannot resume this entry (missing link).': 'Reprise impossible (lien manquant).',
    'Cannot write to download folder': "Impossible d'écrire dans le dossier de téléchargement",
    'Close ALL Windows Terminal windows and reopen one for the new font to take effect, then the icons will render.': "Ferme TOUTES les fenêtres Windows Terminal et rouvres-en une pour que la nouvelle police s'applique, puis les icônes s'afficheront.",
    'Cloudflare auto-solver (FlareSolverr, optional)…': 'Solveur auto Cloudflare (FlareSolverr, optionnel)…',
    'Coflix is rate-limiting / blocking searches right now (HTTP 429). Wait a few minutes, or use another source.': 'Coflix limite/bloque les recherches en ce moment (HTTP 429). Attends quelques minutes, ou utilise une autre source.',
    'Completed': 'Terminé',
    'Could not automatically find Episode': 'Épisode introuvable automatiquement',
    'Could not download': 'Téléchargement impossible',
    'Could not finalize download:': 'Impossible de finaliser le téléchargement :',
    'Could not find a package manager for ImageMagick. Install it manually to enable posters': "Aucun gestionnaire de paquets trouvé pour ImageMagick. Installe-le manuellement pour activer les pochettes",
    'Could not load movie:': 'Impossible de charger le film :',
    'Could not load season:': 'Impossible de charger la saison :',
    'Could not save subtitle next to video:': "Impossible d'enregistrer le sous-titre à côté de la vidéo :",
    'Could not start FlareSolverr': 'Impossible de démarrer FlareSolverr',
    'Download completed in': 'Téléchargement terminé dans',
    'Download error:': 'Erreur de téléchargement :',
    'Download failed': 'Téléchargement échoué',
    'Something went wrong. The details were saved in:': 'Une erreur est survenue. Les détails sont enregistrés dans :',
    'Something went wrong on this page. FreeFlix CLI goes back to the start.': "Une erreur est survenue sur cette page. FreeFlix CLI revient à l'accueil.",
    'This player does not give the file: trying the others…': 'Ce lecteur ne donne pas le fichier : essai des autres…',
    'No player gives this file for now. Try again later, or in another language.': 'Aucun lecteur ne donne ce fichier pour le moment. Réessaie plus tard, ou dans une autre langue.',
    'Download interrupted by user.': "Téléchargement interrompu par l'utilisateur.",
    'Downloading': 'Téléchargement de',
    'Downloading Anime4K shaders…': 'Téléchargement des shaders Anime4K…',
    'Downloading torrent into': 'Téléchargement du torrent dans',
    'Enter': 'Entrée',
    'Enter IMDB ID manually (e.g. tt0388629)': "Saisis l'ID IMDB manuellement (ex. tt0388629)",
    'Enter IMDB ID manually (e.g. tt0388629, leave blank to skip)': "Saisis l'ID IMDB manuellement (ex. tt0388629, vide pour ignorer)",
    'Enter manually': 'Saisir manuellement',
    'Ep': 'Ép',
    'Episode number (default 1)': "Numéro d'épisode (défaut 1)",
    'Error fetching Cinemeta details:': 'Erreur de récupération des détails Cinemeta :',
    'Error fetching Cinemeta search data:': 'Erreur de récupération Cinemeta :',
    'Error loading content:': 'Erreur de chargement du contenu :',
    'Error loading episode:': "Erreur de chargement de l'épisode :",
    'Error loading season:': 'Erreur de chargement de la saison :',
    'Error monitoring browser player:': 'Erreur de suivi du lecteur navigateur :',
    'Error resolving player:': 'Erreur de résolution du lecteur :',
    'Error resolving stream URL:': "Erreur de résolution de l'URL du flux :",
    'Error running player via proxy:': 'Erreur de lancement du lecteur via le proxy :',
    'Error running player:': 'Erreur de lancement du lecteur :',
    'Esc': 'Échap',
    'Esc Esc : cancel': 'Échap Échap : annuler',
    'Esc again to cancel': 'Échap pour annuler',
    'This uqload stream is a short placeholder. Choose another player.':
        'Ce flux uqload est un extrait de 30 s. Choisis un autre lecteur.',
    'again to cancel': 'encore pour annuler',
    "An older FreeFlix CLI installation shadows the app.":
        "Une ancienne installation de FreeFlix CLI masque l’application.",
    "Remove it with:": "Supprime-la avec :",
    "FreeFlix CLI App now runs as its own application (WezTerm-based): sharper posters, real icons, no terminal setup needed.":
        "FreeFlix CLI App est maintenant une application à part entière (basée sur "
        "WezTerm) : pochettes plus nettes, vraies icônes, aucun réglage de "
        "terminal à faire.",
    "Opening the download for your system…":
        "Ouverture du téléchargement pour ton système…",
    "Downloading WezTerm (the terminal FreeFlix CLI uses)…":
        "Téléchargement de WezTerm (le terminal utilisé par FreeFlix CLI)…",
    'Anime posters (ImageMagick + chafa)…':
        "Pochettes d'anime (ImageMagick + chafa)…",
    'Could not find a package manager for chafa. Install it manually to enable posters on terminals without sixel':
        'Aucun gestionnaire de paquets trouvé pour chafa. Installe-le manuellement pour activer les pochettes sur les terminaux sans sixel',
    'chafa draws the poster as Unicode blocks on terminals without sixel (optional).':
        'chafa affiche la pochette en blocs Unicode sur les terminaux sans sixel (optionnel).',
    'Install chafa now?':
        'Installer chafa maintenant ?',
    'ImageMagick already installed — sixel posters enabled':
        'ImageMagick déjà installé — pochettes sixel activées',
    'ImageMagick renders anime covers as sharp sixel posters inside the terminal (optional).':
        "ImageMagick affiche les pochettes d'anime en sixel net dans le terminal (optionnel).",
    'installed — sixel posters enabled':
        'installé — pochettes sixel activées',
    'sequential retry': 'nouvelle tentative séquentielle',
    'This player returned a very short video (ad/preview), not the episode. Pick another server.':
        "Ce lecteur a renvoyé une vidéo très courte (pub/aperçu), pas l'épisode. Choisis un autre serveur.",
    'sequential retry (1 fragment at a time)…': 'nouvelle tentative séquentielle (1 fragment à la fois)…',
    'Esc again to go back': 'Échap à nouveau pour retour',
    'Esc again to decline': 'Échap à nouveau pour refuser',
    'Failed to download subtitles:': 'Échec du téléchargement des sous-titres :',
    'Failed to load (network/source issue):': 'Chargement échoué (problème réseau/source) :',
    'Failed to load (network/source issue).': 'Chargement échoué (problème réseau/source).',
    'Failed to load season (network/source issue):': 'Chargement de la saison échoué (problème réseau/source) :',
    'Fetching AniList data for ID:': "Récupération des données AniList pour l'ID :",
    'Finalizing upgrade': 'Finalisation de la mise à jour',
    'Finished': 'Terminé',
    'Finishing up…': 'Finalisation…',
    'Fix Anime4K shader toggle on Windows': 'Corrige le basculement des shaders Anime4K sur Windows',
    'FlareSolverr set to auto-start on boot': 'FlareSolverr configuré pour démarrer au boot',
    'Font face -> CaskaydiaCove Nerd Font.': 'Police -> CaskaydiaCove Nerd Font.',
    'Found Episode': 'Épisode trouvé',
    'Found progress:': 'Progression trouvée :',
    'Found sequel:': 'Suite trouvée :',
    'FreeFlix CLI — Android setup (Termux / proot)': 'FreeFlix CLI — installation Android (Termux / proot)',
    'FreeFlix CLI: scan history for new anime episodes': "FreeFlix CLI : scan de l'historique (nouveaux épisodes)",
    'GPUs detected :': 'GPU détectés :',
    'Getting stream URL...': "Récupération de l'URL du flux…",
    'Headers:': 'En-têtes :',
    "If mpv/VLC aren't found immediately, open a NEW terminal so the PATH refreshes, then run `freeflix` again.": 'Si mpv/VLC sont introuvables, ouvre un NOUVEAU terminal pour actualiser le PATH, puis relance `freeflix`.',
    'In Windows Terminal: Settings > Defaults > Appearance >': 'Dans Windows Terminal : Paramètres > Valeurs par défaut > Apparence >',
    'Install': 'Installer',
    'Install Docker Desktop to enable FlareSolverr:': 'Installe Docker Desktop pour activer FlareSolverr :',
    'Install Nerd Font for crisp icons': 'Installe la Nerd Font pour des icônes nettes',
    'Install Podman now?': 'Installer Podman maintenant ?',
    'Install a PRIME wrapper so standalone mpv uses the': 'Installe un wrapper PRIME pour que mpv seul utilise le',
    'Install a container runtime to enable FlareSolverr, e.g.:': 'Installe un moteur de conteneurs pour activer FlareSolverr, ex. :',
    'Install ImageMagick now?': 'Installer ImageMagick maintenant ?',
    'Install it manually, then try again.': 'Installe-le manuellement, puis réessaie.',
    'Install it now? [Y/n] ': "L'installer maintenant ? [Y/n] ",
    'Install missing tools': 'Installer les outils manquants',
    'Install via': 'Installe via',
    'Install with:': 'Installe avec :',
    'Installing': 'Installation de',
    'Installing Nerd Font (crisp icons)…': 'Installation de la Nerd Font (icônes nettes)…',
    'Installing PRIME wrapper…': 'Installation du wrapper PRIME…',
    'Installing dependencies…': 'Installation des dépendances…',
    'Installing media players (mpv + VLC)…': 'Installation des lecteurs (mpv + VLC)…',
    'Installing mpv configuration…': 'Installation de la config mpv…',
    'Installing yt-dlp + ffmpeg + aria2 + ImageMagick…': 'Installation de yt-dlp + ffmpeg + aria2 + ImageMagick…',
    'Installing:': 'Installation de :',
    'Launching': 'Lancement de',
    'Linked to': 'Lié à',
    'Loading Movie:': 'Chargement du film :',
    'Loading Season:': 'Chargement de la saison :',
    'Loading stream from': 'Chargement du flux depuis',
    'Movies · Series · Anime': 'Films · Séries · Anime',
    'Movies · Series · Anime — straight from your terminal': 'Films · Séries · Anime — depuis ton terminal',
    'Multi-file torrent: playing the largest file.': 'Torrent multi-fichiers : lecture du plus gros fichier.',
    'Neither aria2c nor yt-dlp is installed.': 'Ni aria2c ni yt-dlp ne sont installés.',
    'Nerd Font install failed:': 'Installation de la Nerd Font échouée :',
    'Nerd Font install via brew failed:': 'Installation de la Nerd Font via brew échouée :',
    'New FreeFlix CLI episodes available': 'Nouveaux épisodes FreeFlix CLI dispo',
    'Next:': 'Suivant :',
    'No package manager found (pkg/apt). Install ffmpeg/aria2 manually.': 'Aucun gestionnaire de paquets trouvé (pkg/apt). Installe ffmpeg/aria2 manuellement.',
    'No package manager found to install': 'Aucun gestionnaire de paquets pour installer',
    'No results for English title. Trying Romaji:': 'Pas de résultat pour le titre anglais. Essai du romaji :',
    'No results for full title. Trying cleaned:': 'Pas de résultat pour le titre complet. Essai du titre nettoyé :',
    'No source subtitles; trying OpenSubtitles fallback': 'Pas de sous-titres de la source ; essai du repli OpenSubtitles',
    'No supported streams found (no direct M3U8 or recognised players).': 'Aucun flux compatible trouvé (pas de M3U8 direct ni de lecteur reconnu).',
    'Not Set': 'Non défini',
    'Not enough data yet — leaving the download running in the foreground.': 'Pas encore assez de données — le téléchargement continue au premier plan.',
    'Note: VLC natively struggles to sync external subtitles on HLS/M3U8 streams (subtitles may flash). Strongly recommend using MPV instead.': 'Note : VLC peine à synchroniser les sous-titres externes sur les flux HLS/M3U8 (clignotements possibles). Utilise plutôt MPV.',
    'Nvidia Control Panel → Manage 3D settings': 'Panneau de config Nvidia → Gérer les paramètres 3D',
    'OpenSubtitles lookup skipped:': 'Recherche OpenSubtitles ignorée :',
    'OpenSubtitles match downloaded:': 'Sous-titre OpenSubtitles téléchargé :',
    'Option A — Windows Graphics Settings (easiest)': 'Option A — Réglages graphiques Windows (le plus simple)',
    'Option B — Nvidia Control Panel (per-app profile)': 'Option B — Panneau de config Nvidia (profil par app)',
    'Options → High performance → Save': 'Options → Hautes performances → Enregistrer',
    'Output:': 'Dossier :',
    'Play Episode': "Lire l'épisode",
    'Playing (download continues in background):': 'Lecture (le téléchargement continue en arrière-plan) :',
    'Playback finished (end of video or manually marked).': 'Lecture terminée (fin de la vidéo ou arrêt manuel).',
    'Playback interrupted by user.': "Lecture interrompue par l'utilisateur.",
    'Please select:': 'Choisis :',
    'Preferred graphics processor': 'Processeur graphique préféré',
    'Press Enter to continue...': 'Appuie sur Entrée pour continuer…',
    'Press Enter or click to continue...': 'Appuie sur Entrée ou clique pour continuer…',
    'Press Enter to go back...': 'Appuie sur Entrée pour revenir…',
    'Proceed?': 'Continuer ?',
    'Program Settings tab → Add → pick mpv.exe': 'Onglet Paramètres de programme → Ajouter → choisis mpv.exe',
    'Pulling & starting FlareSolverr via': 'Récupération & démarrage de FlareSolverr via',
    'Quality:': 'Qualité :',
    'Request Error:': 'Erreur de requête :',
    'Resolved to:': 'Lien résolu :',
    'Resolving player link:': 'Résolution du lien lecteur :',
    'Resolving stream for:': 'Résolution du flux pour :',
    'Resume it later by re-selecting the same torrent.': 'Reprends-le plus tard en re-choisissant le même torrent.',
    'Resuming at': 'Reprise à',
    'Run FreeFlix CLI episode scan once a day': 'Scan quotidien FreeFlix CLI (nouveaux épisodes)',
    'Search error:': 'Erreur de recherche :',
    'Search failed (network/source issue):': 'Recherche échouée (problème réseau/source) :',
    'Search failed:': 'Échec de la recherche :',
    'Search scope:': 'Portée de la recherche :',
    "Search query (Title or AniList ID) (or 'exit' to back)": 'Recherche (titre ou ID AniList) (ou « exit » pour revenir)',
    'Searching AniList by Title:': 'Recherche AniList par titre :',
    'Searching Cinemeta for': 'Recherche Cinemeta pour',
    'Searching nyaa.si for': 'Recherche sur nyaa.si de',
    'Season number (default 1)': 'Numéro de saison (défaut 1)',
    'Select': 'Choisis',
    'Select IMDB match for': 'Choisis la correspondance IMDB pour',
    'Select Season (for subtitles mapping):': 'Choisis la saison (pour les sous-titres) :',
    'Selected subtitle:': 'Sous-titre choisi :',
    'Set': 'Défini',
    'Set up FlareSolverr via': 'Configurer FlareSolverr via',
    'Set your terminal font to': 'Règle la police de ton terminal sur',
    'Settings → System → Display → Graphics': 'Paramètres → Système → Affichage → Graphiques',
    'Setup complete. Launching FreeFlix CLI…': 'Installation terminée. Lancement de FreeFlix CLI…',
    'This entry cannot be resumed automatically.':
        'Cette entrée ne peut pas être reprise automatiquement.',
    'Some mpv files could not be downloaded. Setup will retry on the next launch (network or GitHub may be blocked right now).':
        "Certains fichiers mpv n'ont pas pu être téléchargés. L'installation réessaiera au prochain lancement (réseau ou GitHub bloqué pour le moment).",
    'Skipped': 'Ignoré(s)',
    'Starting download (sequential pieces for early playback)...': 'Démarrage du téléchargement (morceaux séquentiels pour lecture anticipée)…',
    'Starting playback:': 'Démarrage de la lecture :',
    'sudo apt install aria2 / sudo dnf install aria2 / brew install aria2': 'sudo apt install aria2 / sudo dnf install aria2 / brew install aria2',
    'Stream URL:': 'URL du flux :',
    'Subtitle saved:': 'Sous-titre enregistré :',
    'Target:': 'Cible :',
    'The': 'Le',
    'Then in FreeFlix CLI: Settings > Icon Style -> nerd.': "Puis dans FreeFlix CLI : Paramètres > Style d'icônes -> nerd.",
    'Torrent download finished:': 'Téléchargement du torrent terminé :',
    'Trying cleaned Romaji:': 'Essai du romaji nettoyé :',
    'Unicode blocks': 'blocs Unicode',
    'Unknown': 'Inconnu',
    'Unsupported OS': 'OS non supporté',
    'Updating AniList to episode': "Mise à jour AniList vers l'épisode",
    'Updating mapping to use episode': "Suivi basculé vers l'épisode",
    'Waiting for playback to finish in browser... (Close the tab to continue)': "En attente de la fin de la lecture dans le navigateur… (Ferme l'onglet pour continuer)",
    'Windows GPU offload :': 'Offload GPU Windows :',
    'Windows Terminal font set to the Nerd Font': 'Police de Windows Terminal réglée sur la Nerd Font',
    'Windows Terminal font set to the Nerd Font — reopen the terminal to see the icons.': 'Police de Windows Terminal réglée sur la Nerd Font — rouvre le terminal pour voir les icônes.',
    'all servers failed': 'tous les serveurs ont échoué',
    'already installed': 'déjà installé',
    'already installed — kept': 'déjà installé — conservé (tes réglages ne sont pas écrasés)',
    'aria2c is not installed (required for torrent downloads).': "aria2c n'est pas installé (requis pour les téléchargements torrent).",
    'auto (best available)': 'auto (meilleure dispo)',
    'auto (best pixel protocol, else blocks)': 'auto (meilleur protocole pixel, sinon blocs)',
    'auto (detect nvidia-smi)': 'auto (détecte nvidia-smi)',
    'blocks (Unicode blocks everywhere)': 'blocs (blocs Unicode partout)',
    'checksum MISMATCH — refusing to install a possibly tampered binary.': 'somme de contrôle INCORRECTE — installation refusée (binaire peut-être altéré).',
    'checksum mismatch — this config changed upstream after the FreeFlix CLI release.':
        'somme de contrôle différente — cette config a changé en amont après la sortie de FreeFlix CLI.',
    'FreeFlix CLI repairs this automatically on the next launch — no action needed.':
        'FreeFlix CLI corrige ça automatiquement au prochain lancement — rien à faire de ton côté.',
    'Upgrade FreeFlix CLI (uv tool upgrade freeflix-cli -U), then retry.':
        'Mets FreeFlix CLI à jour (uv tool upgrade freeflix-cli -U), puis réessaie.',
    'dGPU': 'dGPU',
    'dGPU detected': 'dGPU détecté',
    'dead': 'mort',
    'directly': 'directement',
    'done': 'terminé',
    'download failed': 'téléchargement échoué',
    'download looks truncated/invalid': 'téléchargement tronqué/invalide',
    'emoji (works everywhere)': 'emoji (marche partout)',
    'ep': 'ép',
    'episode(s)': 'épisode(s)',
    'eps': 'ép',
    'exceeds max episodes': "dépasse le max d'épisodes",
    'exit code': 'code de sortie',
    'exited with code': "s'est terminé avec le code",
    'expected': 'attendu',
    'failed, trying next…': 'échoué, essai du suivant…',
    'failed. What would you like to do?': 'a échoué. Que veux-tu faire ?',
    'finished:': 'terminé :',
    'first run downloads ~Chromium': 'le premier lancement télécharge ~Chromium',
    'first-run setup': 'installation initiale',
    'for this AniList entry.': 'pour cette entrée AniList.',
    'got': 'obtenu',
    'iTerm2 (sharp)': 'iTerm2 (net)',
    'in your terminal settings': 'dans les réglages de ton terminal',
    'install Nerd Font manually': 'installe la Nerd Font manuellement',
    'install failed': 'installation échouée',
    'installed': 'installé',
    'installed but not yet on PATH — open a NEW terminal and relaunch freeflix.': 'installé mais pas encore dans le PATH — ouvre un NOUVEAU terminal et relance freeflix.',
    'installed — anime posters enabled': "installé — pochettes d'anime activées",
    'installs': 'installe',
    'is not in your PATH — add this to ~/.bashrc / ~/.zshrc :': "n'est pas dans ton PATH — ajoute ceci à ~/.bashrc / ~/.zshrc :",
    'is not installed or not in PATH.': "n'est pas installé ou absent du PATH.",
    'is not installed.': "n'est pas installé.",
    'kitty graphics (sharp)': 'graphiques kitty (net)',
    'manually (Windows Terminal > Settings > Defaults > Appearance > Font face), then reopen the terminal.': 'manuellement (Windows Terminal > Paramètres > Valeurs par défaut > Apparence > Police), puis rouvre le terminal.',
    'manually.': 'manuellement.',
    'mpv is not installed (required to watch while downloading).': 'mpv est requis pour regarder pendant le téléchargement.',
    'nerd (crisp icons, needs a Nerd Font)': 'nerd (icônes nettes, nécessite une Nerd Font)',
    'no match': 'aucun résultat',
    'no players, skipping.': 'pas de lecteur, ignoré.',
    'no supported players, skipping.': 'pas de lecteur compatible, ignoré.',
    'now via': 'maintenant via',
    'now?': 'maintenant ?',
    'off (always iGPU)': 'off (toujours iGPU)',
    'on (force Nvidia)': 'on (force Nvidia)',
    'on Anime-Sama': 'sur Anime-Sama',
    'on new entry...': 'sur la nouvelle entrée…',
    'refusing to install.': 'installation refusée.',
    'server': 'serveur',
    'sixel (force photo quality — needs terminal Sixel)': 'sixel (force qualité photo — nécessite Sixel)',
    'sixel (sharp)': 'sixel (net)',
    'skipped:': 'ignoré :',
    'starting download': 'téléchargement en cours',
    'starting…': 'démarrage…',
    'still not found — install manually': 'toujours introuvable — installe-la manuellement',
    'still not found — posters will stay off for now': "toujours introuvable — les pochettes restent désactivées pour l'instant",
    'subtitles found.': 'sous-titres trouvés.',
    'subtitles...': 'sous-titres…',
    'sudo may ask your password': 'sudo peut demander ton mot de passe',
    'suggests': 'suggère',
    'then re-run `freeflix --setup`.': 'puis relance `freeflix --setup`.',
    'unsupported stream(s).': 'flux non supporté(s).',
    'via': 'via',
    'via Proxy': 'via le proxy',
    'via winget…': 'via winget…',
    "winget not found. Install 'App Installer' from the Microsoft Store, or install mpv and VLC manually, so FreeFlix CLI can launch them.": 'winget introuvable. Installe « App Installer » depuis le Microsoft Store, ou installe mpv et VLC manuellement, pour que FreeFlix CLI puisse les lancer.',
    'yt-dlp is required for HLS streams but is not installed.': "yt-dlp est requis pour les flux HLS mais n'est pas installé.",
    '↑/↓ navigate · type to filter · Enter · Esc': '↑/↓ naviguer · taper pour filtrer · Entrée · Échap',
    '🌊 Nyaa.si Torrents': '🌊 Torrents Nyaa.si',
    'launch the TUI': "lance l'interface",
    're-run setup : anime + interface language, then deps':
        "relance l'install : langue anime + interface, puis dépendances",
    'run system diagnostic': 'diagnostic système',
    'live-test every source (search + resolve)':
        'teste chaque source en direct (recherche + résolution)',
    'diagnostic + upload to Gist': 'diagnostic + envoi sur Gist',
    'print DEBUG to the console (also always logged)':
        'affiche le DEBUG dans la console (toujours loggué aussi)',
    'print the installed version': 'affiche la version installée',
    'this message': 'ce message',
    'log file :': 'fichier log :',
    'freeflix — terminal streaming for movies / series / anime\n':
        'freeflix — streaming terminal pour films / séries / anime\n',
    'Warning: 0 seeders — this torrent may never complete.': 'Attention : 0 seeder — ce torrent risque de ne jamais finir.',
    'Warning: Could not save progress:': 'Attention : progression non sauvegardée :',
    'Warning: Failed to load local config from': 'Attention : config locale illisible depuis',
    'Error: No valid decryption found.': 'Erreur : déchiffrement impossible.',
    'Connection error:': 'Erreur de connexion :',
    'Proxy on': 'Proxy sur',
    'Ctrl+C to quit.': 'Ctrl+C pour quitter.',
    'Stopping.': 'Arrêt.',
    'Menus': 'Menus',
    'Latest EN movies, torrents': 'Derniers films EN, torrents',
    'Latest uploads': 'Derniers ajouts',
    '🆕 Latest uploads': '🆕 Derniers ajouts',
    'Search by title': 'Recherche par titre',
    '🔍 Search by title': '🔍 Recherche par titre',
    'Latest movies:': 'Derniers films :',
    'Loading latest movies…': 'Chargement des derniers films…',
    'Select quality:': 'Choisis la qualité :',
    'Done.': 'Terminé.',
    'Anime (all)': 'Anime (tout)',
    'Anime — English-translated': 'Anime — Traduit en anglais',
    'Anime — Raw': 'Anime — Raw',
    'Manga': 'Manga',
    'Trusted uploads only': 'Uploads de confiance uniquement',
    'Everything (all categories)': 'Tout (toutes catégories)',
    'Loading trending anime…': 'Chargement des animes tendance…',
    'Latest is empty right now — falling back to search.':
        'Nouveautés vides pour le moment — bascule sur la recherche.',
    'Search query (blank = latest, Title or AniList ID) (or \'exit\' to back)':
        'Recherche (vide = nouveautés, titre ou ID AniList) (ou « exit » pour revenir)',
    'Search query (blank = latest, or \'exit\' to back)':
        'Recherche (vide = nouveautés, ou « exit » pour revenir)',
    'Enter Movie title (blank = latest)':
        'Titre du film (vide = nouveautés)',
    'Enter Series title (blank = latest)':
        'Titre de la série (vide = nouveautés)',
    'Latest episodes': 'Derniers épisodes',
    'Loading latest torrents…': 'Chargement des derniers torrents…',
    'Stream': 'Lire en streaming',
    'Download + Watch': 'Télécharger + Regarder',
    'Series episodes (EZTV)': 'Épisodes séries (EZTV)',
    'Batch download (multi-select)': 'Téléchargement groupé (multi-sélection)',
    'Stream via GoldenAnime?': 'Lire via GoldenAnime ?',
    'Stream:': 'Streaming :',
    '📺 Series episodes (EZTV)': '📺 Épisodes séries (EZTV)',
    'Searching EZTV…': 'Recherche EZTV…',
    'No releases found (try another episode).':
        'Aucune release (essaie un autre épisode).',
    'EN sub + dub': 'EN sub + dub',
    # ── Download / streaming robustness ──
    "Retrying download to fetch the missing parts…":
        "Nouvelle tentative pour récupérer les parties manquantes…",
    "The download produced no playable file.":
        "Le téléchargement n’a produit aucun fichier lisible.",
    "The downloaded file is incomplete or unreadable":
        "Le fichier téléchargé est incomplet ou illisible",
    "Retrying to fetch the missing parts…":
        "Nouvelle tentative pour récupérer les parties manquantes…",
    "video is shorter than expected (missing segments)":
        "la vidéo est plus courte que prévu (segments manquants)",
    "file size does not match the server (missing data)":
        "la taille du fichier ne correspond pas au serveur (données manquantes)",
    "file cannot be decoded": "le fichier ne peut pas être décodé",
    "file is empty": "le fichier est vide",
    "file is missing": "le fichier est introuvable",

    # ── In-app update ──
    'Do you want to update now?': 'Voulez-vous mettre à jour maintenant ?',
    'Your choice': 'Votre choix',
    '(y/n)': '(o/n)',
    'New dependencies, if any, are installed automatically.':
        'Les nouvelles dépendances, s’il y en a, sont installées automatiquement.',
    'New tools required by this version will be installed after the restart.':
        'Les nouveaux outils requis par cette version seront installés après le redémarrage.',
    'Updating FreeFlix CLI…': 'Mise à jour de FreeFlix CLI…',
    'Update installed:': 'Mise à jour installée :',
    'Update failed:': 'Échec de la mise à jour :',
    'FreeFlix CLI is closing so the update can replace it. Start FreeFlix CLI again in a minute: the result is shown at the next launch.':
        'FreeFlix CLI se ferme pour que la mise à jour puisse remplacer le '
        'programme. Relance FreeFlix CLI dans une minute : le résultat '
        's’affiche au prochain lancement.',
    'Close the other FreeFlix CLI windows first, then update again.':
        'Ferme les autres fenêtres FreeFlix CLI d’abord, puis relance la mise à jour.',
    'The last update was installed.': 'La dernière mise à jour est installée.',
    'The last update failed. Details:':
        'La dernière mise à jour a échoué. Détails :',
    'Update failed.': 'Échec de la mise à jour.',
    "Update FreeFlix CLI": "Mettre à jour FreeFlix CLI",
    "uv tool": "outil uv",
    "Python package": "paquet Python",
    "standalone .exe": "exécutable autonome",
    "managed by": "géré par",
    "Could not check for updates:": "Impossible de vérifier les mises à jour :",
    "Checking for the latest version…":
        "Vérification de la dernière version…",
    "Update now": "Mettre à jour maintenant",
    "Update": "Mettre à jour",

    'The usual update path failed — trying the fallback.':
        'La mise à jour habituelle a échoué — tentative de secours en cours.',
    'FreeFlix CLI will retry on the next launch. Nothing else is required from you.':
        'FreeFlix CLI réessaiera au prochain lancement. Rien d’autre n’est à faire '
        'de ton côté.',
    'automatic (dependency package)': 'automatique (paquet de dépendances)',
    'Update failed. You can retry manually:':
        'La mise à jour a échoué. Tu peux réessayer manuellement :',
    'Could not find how FreeFlix CLI was installed.':
        "Impossible de déterminer comment FreeFlix CLI a été installé.",
    'Running from a source checkout — nothing to install.':
        'Lancement depuis le code source — rien à installer.',
    'FreeFlix CLI is up to date:': 'FreeFlix CLI est à jour :',
    'Download the latest version here:':
        'Télécharge la dernière version ici :',
    'This standalone FreeFlix.exe cannot update itself.':
        'Ce FreeFlix.exe autonome ne peut pas se mettre à jour lui-même.',
    'Download the new .exe here, then replace the old one:':
        'Télécharge le nouvel .exe ici, puis remplace l’ancien :',
    'Press Enter to restart FreeFlix CLI with the new version.':
        "Appuie sur Entrée pour relancer FreeFlix CLI avec la nouvelle version.",
    # ── Anime-Sama weekly planning ──
    'Weekly planning': 'Planning de la semaine',
    'Search an anime': 'Rechercher un anime',
    'Planning of the moment': 'Planning du moment',
    'Loading the planning…': 'Chargement du planning…',
    'Planning unavailable:': 'Planning indisponible :',
    'Released': 'Sorti',
    'Not yet released': 'Pas encore sorti',
    'out': 'sortis',
    'No anime in the planning right now.':
        'Aucun anime dans le planning pour le moment.',
    'Follow the latest released episode': 'Suivre le dernier épisode sorti',
    'Browse seasons': 'Parcourir les saisons',
    "The announced episode isn't online yet.":
        "L'épisode annoncé n'est pas encore en ligne.",
    'Papystreaming is Cloudflare-protected right now.':
        'Papystreaming est protégé par Cloudflare pour le moment.',
    'Papystreaming is Cloudflare-protected (this mirror answers a challenge). Try Papystreaming later, or use GoldenMS/French-Stream/Coflix for this title.':
        'Papystreaming est protégé par Cloudflare (ce miroir répond un défi). '
        'Réessaie plus tard, ou utilise GoldenMS/French-Stream/Coflix pour ce titre.',
    'Settings → Cloudflare token : paste your cf_clearance cookie (+ User-Agent) to unlock it.':
        'Réglages → jeton Cloudflare : colle ton cookie cf_clearance (+ User-Agent) pour le débloquer.',
    'Loading stream from HiAnime…': 'Chargement du flux HiAnime…',
    'Fetching torrent metadata…': 'Récupération des métadonnées du torrent…',
    'Batch finished:': 'Téléchargements terminés :',
    'Select torrents to download:': 'Choisis les torrents à télécharger :',
    '☰ Batch download (multi-select)': '☰ Téléchargement groupé (multi-sélection)',
    'Week activity': 'Activité 7j',
    'Tip: press / to filter any long list':
        'Astuce : / filtre les longues listes',
    'Tip: press ? anywhere for keyboard shortcuts':
        'Astuce : ? affiche les raccourcis partout',
    'Tip: CTRL+1 toggles Anime4K in mpv':
        'Astuce : CTRL+1 active Anime4K dans mpv',
    'Tip: Esc Esc cancels a running download':
        'Astuce : Échap Échap annule un téléchargement',
    'Tip: your progress can sync to AniList from Settings':
        'Astuce : ton suivi peut se synchroniser AniList depuis Réglages',
    'offline-mode : remote': 'mode hors-ligne : distant',
    'unavailable, using local defaults': 'indisponible, défauts locaux utilisés',
    'AniList: your token is invalid or expired. Settings → AniList → Change token.':
        "AniList : ton jeton est invalide ou expiré. "
        "Réglages → AniList → Changer le jeton.",
    'AniList is unreachable right now:': 'AniList est injoignable pour le moment :',
    # ── Match / football (YacineTV) ──
    'Match': 'Match',
    'Football': 'Football',
    'Football matches': 'Matchs de football',
    'Cameroon time (UTC+1)': 'Heure du Cameroun (UTC+1)',
    'Select a match': 'Choisis un match',
    'Select quality': 'Choisis la qualité',
    'Choose the quality': 'Choisis la qualité',
    'Loading matches…': 'Chargement des matchs…',
    'Matches unavailable:': 'Matchs indisponibles :',
    'Showing cached matches — network unavailable.':
        'Affichage des matchs en cache — réseau indisponible.',
    'No football matches right now.':
        'Aucun match de football pour le moment.',
    'Loading streams…': 'Chargement des flux…',
    "The channel's server refuses to give the stream for this match right now.":
        'Le serveur de la chaîne refuse de fournir le flux de ce match pour '
        'le moment.',
    'FreeFlix CLI will try again automatically — pick another match, or come back in a few minutes.':
        'FreeFlix CLI réessaiera automatiquement — choisis un autre match ou '
        'reviens dans quelques minutes.',
    'Streams unavailable:': 'Flux indisponibles :',
    'No stream available for this match.':
        'Aucun flux disponible pour ce match.',
    'Resolving the stream link…': 'Résolution du lien du flux…',
    'Checking the players…': 'Vérification des lecteurs…',
    'This player could not be opened by the site.':
        'Ce lecteur n’a pas pu être ouvert par le site.',
    'Pick another player, or try again in a moment.':
        'Choisis un autre lecteur, ou réessaie dans un instant.',
    'Auto (best quality)': 'Auto (meilleure qualité)',
    'Auto quality:': 'Qualité auto :',
    'Copy a stream URL': 'Copier l’URL d’un flux',
    'Copy which stream URL?': 'Copier l’URL de quel flux ?',
    'Stream URL copied:': 'URL du flux copiée :',
    'Open with FDM': 'Ouvrir avec FDM',
    'Sent to Free Download Manager.': 'Envoyé à Free Download Manager.',
    'FDM does not receive the HTTP headers: if it fails there, use Resume download.':
        'FDM ne reçoit pas les en-têtes HTTP : s’il échoue, utilise Reprendre le téléchargement.',
    'Could not start Free Download Manager.':
        'Impossible de lancer Free Download Manager.',
    'Player page URL copied (stream not resolved):':
        'URL de la page du lecteur copiée (flux non résolu) :',
    'Could not copy automatically. Select the URL below:':
        'Copie automatique impossible. Sélectionne l’URL ci-dessous :',
    'Selected quality:': 'Qualité sélectionnée :',
    'Could not start the match stream.':
        'Impossible de lancer le flux du match.',
    'Tomorrow': 'Demain',
    'Upcoming': 'À venir',
    'LIVE': 'EN DIRECT',
    'Match streams use mpv or VLC; launching mpv.':
        'Les matchs utilisent mpv ou VLC ; lancement de mpv.',
    'The stream ended unexpectedly.':
        'Le flux s’est arrêté de façon inattendue.',
    'The channel\'s CDN answers 404 for the video segments (temporary outage or geo-block). Try another source.':
        'Le CDN de la chaîne répond 404 sur les segments vidéo (panne '
        'temporaire ou blocage géographique). Essaie une autre source.',
    "The channel's server refuses this stream (403). Try another match.":
        'Le serveur de la chaîne refuse ce flux (403). Essaie un autre match.',
    "The channel's server is unreachable right now.":
        'Le serveur de la chaîne est injoignable pour le moment.',
    'The channel sent an undecodable stream. Try another match.':
        'La chaîne envoie un flux indécodable. Essaie un autre match.',
    'Playing in VLC…': 'Lecture dans VLC…',
    'VLC stopped early. Log:': 'VLC s’est arrêté trop tôt. Journal :',
    'Movies, Series & Anime': 'Films, Séries & Anime',
    'LIVE now': 'En direct',
    'Channel server unreachable (DNS).':
        'Serveur de la chaîne injoignable (DNS).',
    'The stream has no data (offline).':
        'Le flux ne diffuse aucune donnée (hors ligne).',
    'Channel server refused the stream.':
        'Le serveur de la chaîne refuse le flux.',
    'Cannot play this match:': 'Impossible de lire ce match :',
    'Trying another source:': 'Essai d’une autre source :',
    'This channel is often blocked or taken down; try another match.':
        'Cette chaîne est souvent bloquée ou retirée ; essaie un autre match.',
    'The catalogue is empty between match days; try again later.':
        'Le catalogue est vide entre deux journées ; réessaie plus tard.',
    'YacineTV is online but lists no match right now.':
        'YacineTV est en ligne mais ne liste aucun match pour le moment.',
    'No matches available today.':
        'Aucun match disponible aujourd’hui.',
    'Nothing is listed for today; check back tomorrow.':
        'Rien n’est programmé pour aujourd’hui ; reviens demain.',
    "The provider's match feed returned 0 fixtures (server-side, not your connection).":
        'Le flux de matchs du fournisseur renvoie 0 rencontre '
        '(côté serveur, pas ta connexion).',
    'Live TV channels are still available in the main menu.':
        'Les chaînes TV en direct restent disponibles dans le menu principal.',
    'Source:': 'Source :',
    'This stream link has expired (CDN refused the segments).':
        'Ce lien de lecture a expiré (le CDN refuse les segments).',
    'mpv closed immediately — retrying once.':
        'mpv s’est fermé aussitôt — nouvel essai.',
    'Reopen the episode or pick another source to get a fresh link.':
        'Rouvre l’épisode ou choisis une autre source pour obtenir un lien neuf.',
    'The stream is offline (no playable data).':
        'Le flux est hors ligne (aucune donnée lisible).',
    'HTTP 200 · 0 events': 'HTTP 200 · 0 événement',
    'Retry later: the feed usually fills up on match days.':
        'Réessaie plus tard : le flux se remplit généralement les jours de match.',
    'Check your connection, then try again.':
        'Vérifie ta connexion, puis réessaie.',
    'Mbps': 'Mbps',
    'GB/h': 'Go/h',
    'Match player:': 'Lecteur des matchs :',
    'Match player set to:': 'Lecteur des matchs :',
    'Choose a player': 'Choisis un lecteur',
    'No video player found (mpv or VLC).':
        'Aucun lecteur vidéo trouvé (mpv ou VLC).',
    'Auto': 'Auto',
    'mpv is not installed or not in PATH.':
        "mpv n'est pas installé ou absent du PATH.",
    'VLC is not installed or not in PATH.':
        "VLC n'est pas installé ou absent du PATH.",
    'This stream needs mpv or VLC: the required HTTP headers cannot be forwarded to a browser.':
        'Ce flux nécessite mpv ou VLC : les en-têtes HTTP requis ne peuvent pas '
        "être transmis à un navigateur.",
}


def t(text: str) -> str:
    """Translate a string based on the current tracker language."""
    try:
        from .tracker import tracker
    except ImportError:
        return text
    lang = tracker.get_language() or "en"
    if lang == "fr":
        return _FR.get(text, text)
    return text
