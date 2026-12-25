import 'package:flutter/foundation.dart';

import '../src/rust/api/language.dart';

/// Language of the texts ("fr" or "en"); the whole app is rebuilt with it.
final ValueNotifier<String> interfaceLanguage = ValueNotifier('fr');

/// Language in which films, series and anime are played ("fr" or "en").
final ValueNotifier<String> contentLanguage = ValueNotifier('fr');

/// False until the welcome screen has been completed.
final ValueNotifier<bool> languagesChosen = ValueNotifier(true);

void loadLanguages() {
  final prefs = languagePrefs();
  interfaceLanguage.value = prefs.interface_;
  contentLanguage.value = prefs.content;
  languagesChosen.value = prefs.chosen;
}

Future<void> saveLanguages({String? interface, String? content}) async {
  await saveLanguagePrefs(
    interface_: interface ?? interfaceLanguage.value,
    content: content ?? contentLanguage.value,
  );
  contentLanguage.value = content ?? contentLanguage.value;
  interfaceLanguage.value = interface ?? interfaceLanguage.value;
  languagesChosen.value = true;
}

/// Text in the language of the interface. The French text is the key;
/// `{0}`, `{1}`… are replaced by [values].
String tr(String text, [List<Object?> values = const []]) {
  var result = interfaceLanguage.value == 'en' ? english[text] ?? text : text;
  for (final (index, value) in values.indexed) {
    result = result.replaceAll('{$index}', '$value');
  }
  return result;
}

/// Singular or plural form; [count] is `{0}`.
String trCount(
  int count,
  String one,
  String many, [
  List<Object?> values = const [],
]) => tr(count > 1 ? many : one, [count, ...values]);

/// Season and episode names come from the sources, in French or in English.
String trName(String name) {
  final english = interfaceLanguage.value == 'en';
  return name
      .replaceAllMapped(
        RegExp(r'\b(?:Saison|Season)(\s+\d+)', caseSensitive: false),
        (match) => '${english ? 'Season' : 'Saison'}${match[1]}',
      )
      .replaceAllMapped(
        RegExp(r'(?<![\p{L}])[ÉEé]pisode(\s+\d+)', unicode: true),
        (match) => '${english ? 'Episode' : 'Épisode'}${match[1]}',
      );
}

@visibleForTesting
const english = <String, String>{
  'débit min. {0} Mb/s': 'min. {0} Mb/s',
  '{0} Go/h': '{0} GB/h',
  'Direct': 'Live',
  'Les matchs du jour': 'Matches of the day',
  'Les chaînes du monde': 'Channels of the world',
  'Chaînes': 'Channels',
  'Voir les chaînes': 'See the channels',
  'Chaînes indisponibles': 'Channels unavailable',
  'Regardées récemment': 'Watched recently',
  'Mes chaînes': 'My channels',
  'Touche l’étoile d’une chaîne pour la retrouver ici.':
      'Tap the star of a channel to find it here.',
  'Essaie un autre nom, un autre thème ou un autre pays.':
      'Try another name, another theme or another country.',
  'Voir toutes les chaînes': 'See all channels',
  'Résultats': 'Results',
  'Toutes les chaînes': 'All channels',
  'Chercher une chaîne': 'Find a channel',
  'Pays': 'Country',
  'Recherche des vraies qualités…': 'Finding the real qualities…',
  'Cette chaîne ne diffuse pas pour le moment.':
      'This channel is not broadcasting right now.',
  'en cours': 'playing',
  'Autre lecteur': 'Other player',
  'Sport': 'Sport',
  'Info': 'News',
  'Films et séries': 'Films and series',
  'Enfants': 'Kids',
  'Musique': 'Music',
  'Découverte': 'Discovery',
  'Religion': 'Religion',
  'Généralistes': 'General',
  'Appuie sur OK pour lancer': 'Press OK to start',
  'Navigateur de la télé': 'Browser of the TV',
  'Cette télé ne sait pas lire ce film directement. Essaie « Navigateur de la télé », ou un autre lecteur.': 'This TV cannot play this film directly. Try "Browser of the TV", or another player.',
  'Cette télé ne sait pas lire cette vidéo. Essaie une autre qualité, un autre lecteur ou « Navigateur de la télé ».': 'This TV cannot play this video. Try another quality, another player or "Browser of the TV".',
  'La télé ne répond pas. Vérifie qu’elle est allumée et sur le même Wi-Fi.':
      'The TV does not answer. Check that it is on, and on the same Wi-Fi.',
  'Regarder sur la télé': 'Watch on the TV',
  'Recherche des télés…': 'Looking for TVs…',
  'Rien pour l’instant. La télé doit être allumée et sur le même Wi-Fi. Sinon, utilise une des solutions ci-dessous.': 'Nothing yet. The TV must be on, and on the same Wi-Fi. Otherwise, use one of the ways below.',
  'La télé doit être allumée et sur le même Wi-Fi.':
      'The TV must be on, and on the same Wi-Fi.',
  'Pour toute télé qui a Internet : tu tapes une petite adresse, et la vidéo arrive.':
      'For any TV with Internet: type a short address, and the video comes.',
  'Copier l’écran du téléphone': 'Copy the screen of the phone',
  'Pour Kindlink, Miracast et les clés HDMI : ouvre-le d’abord sur la télé, puis choisis-la ici.': 'For Kindlink, Miracast and HDMI sticks: open it on the TV first, then choose the TV here.',
  'Ce téléphone ne propose pas la copie d’écran.':
      'This phone cannot copy its screen.',
  'Connexion à {0}…': 'Connecting to {0}…',
  'Sur {0}': 'On {0}',
  'Ouvre le navigateur Internet de la télé et tape cette adresse :':
      'Open the Internet browser of the TV and type this address:',
  'Arrêter et reprendre ici': 'Stop and go on here',
  'La télé s’est arrêtée. Tu peux continuer ici.':
      'The TV stopped. You can go on here.',
  'Réparation de la vidéo…': 'Repairing the video…',
  'Ce fichier est incomplet ou abîmé. Supprime-le, puis télécharge-le de nouveau.':
      'This file is incomplete or damaged. Delete it, then download it again.',
  'Le direct ne répond plus. Réessaie dans quelques minutes.':
      'The live stream no longer answers. Try again in a few minutes.',
  'Le direct ne répond pas. Nouvel essai dans {0} s.':
      'The live stream does not answer. Trying again in {0} s.',
  'La vidéo n’arrive plus. Vérifie ta connexion, puis réessaie.':
      'The video stopped arriving. Check your connection, then try again.',
  'Connexion trop lente : passage en {0}p.':
      'Slow connection: switching to {0}p.',
  'En direct, on ne peut ni avancer ni reculer.':
      'A live stream cannot be moved forward or back.',
  'Aucun épisode précédent.': 'No previous episode.',
  'Épisode précédent (B)': 'Previous episode (B)',
  'Épisode précédent': 'Previous episode',
  'Tu es en données mobiles : {0} Mo à télécharger.':
      'You are on mobile data: {0} MB to download.',
  'Tu es en données mobiles.': 'You are on mobile data.',
  'Des téléchargements sont en cours : ils s’arrêtent pendant l’installation et reprennent après.': 'Downloads are running: they stop during the installation and go on after it.',
  'Appuie encore pour continuer.': 'Press again to continue.',
  'Impossible de vérifier : pas de connexion ?':
      'Could not check: no connection?',
  'Quitte FreeFlix CLI App, puis glisse la nouvelle version dans Applications.':
      'Quit FreeFlix CLI App, then drag the new version into Applications.',
  'Quitter FreeFlix CLI App': 'Quit FreeFlix CLI App',
  'Mettre à jour ({0} Mo)': 'Update ({0} MB)',
  'La source met trop de temps à répondre. Réessaie dans un instant.':
      'The source is taking too long to answer. Try again in a moment.',
  'La source est injoignable. Vérifie ta connexion, puis réessaie.':
      'The source cannot be reached. Check your connection, then try again.',
  'Cette page n’existe plus sur la source.':
      'This page no longer exists on the source.',
  'La source refuse de répondre pour le moment. Réessaie plus tard.':
      'The source refuses to answer right now. Try again later.',
  'Une erreur est survenue. Réessaie.': 'Something went wrong. Try again.',
  'Série suivie.': 'Added to your list.',
  'Série retirée des suivis.': 'Removed from your list.',
  'Aucun lecteur disponible pour ce titre.':
      'No player available for this title.',
  'Aucun lecteur disponible pour cet épisode.':
      'No player available for this episode.',
  'Autorise l’accès au stockage pour enregistrer dans Download.':
      'Allow storage access to save into Download.',
  'Aucun lecteur de cette source ne répond pour le moment.':
      'No player of this source answers right now.',
  'Qualité du téléchargement': 'Download quality',
  'Auto (meilleure qualité adaptative)': 'Auto (best adaptive quality)',
  'Choisis un lecteur': 'Choose a player',
  'Lancer la lecture': 'Play',
  'Télécharger': 'Download',
  'Ou choisis un lecteur précis :': 'Or choose a given player:',
  'Retour': 'Back',
  'Ne plus suivre': 'Remove from my list',
  'Suivre cette série': 'Add to my list',
  'Fiche indisponible': 'Page unavailable',
  'Réessayer': 'Try again',
  'Reprendre': 'Resume',
  'Lecture': 'Play',
  'Ma liste': 'My list',
  'Aucun lecteur trouvé': 'No player found',
  'Cette source ne propose pas de flux lisible pour ce titre.':
      'This source has no playable stream for this title.',
  'Toutes les langues': 'All languages',
  'Aucune saison': 'No season',
  'Cette série ne contient pas de saison accessible.':
      'This series has no available season.',
  'Épisodes': 'Episodes',
  'Saison indisponible': 'Season unavailable',
  'Aucun épisode trouvé pour cette saison.':
      'No episode found for this season.',
  'Choisir un lecteur': 'Choose a player',
  'Par défaut': 'Default',
  'Genres': 'Genres',
  'Choisis un flux live pour lancer la lecture.':
      'Pick a live stream to start watching.',
  'Film': 'Film',
  'Série': 'Series',
  'Anime': 'Anime',
  'Live TV': 'Live TV',
  'Le fichier terminé est introuvable.': 'The downloaded file cannot be found.',
  'Supprimer le téléchargement ?': 'Delete this download?',
  'La tâche sera retirée de la liste.': 'It will be removed from the list.',
  'Annuler': 'Cancel',
  'Supprimer': 'Delete',
  'Téléchargements': 'Downloads',
  'Regarder hors ligne': 'Watch offline',
  'Téléchargements indisponibles': 'Downloads unavailable',
  'Aucun téléchargement': 'No downloads',
  'Pause': 'Pause',
  'Lire': 'Play',
  'En attente': 'Waiting',
  'Téléchargement': 'Downloading',
  'Mise en pause…': 'Pausing…',
  'En pause': 'Paused',
  'Annulé': 'Cancelled',
  'Terminé': 'Done',
  'Terminés': 'Finished',
  'Erreur': 'Error',
  'Statut inconnu': 'Unknown status',
  'Films du moment': 'Trending films',
  'Nouveaux films': 'New films',
  'Nouvelles séries': 'New series',
  'Films': 'Films',
  'Séries': 'Series',
  'Animes': 'Anime',
  'Animes VO': 'Popular anime',
  'Bonjour': 'Hello',
  'Votre coin cinéma': 'Your home cinema',
  'Rechercher': 'Search',
  'Le catalogue n’a pas répondu': 'The catalogue did not answer',
  'Rien à afficher pour le moment': 'Nothing to show right now',
  'Les sources sont peut-être momentanément indisponibles. Réessaie dans un instant.':
      'The sources may be down for a moment. Try again shortly.',
  'Continuer à regarder': 'Continue watching',
  'Continuer depuis AniList': 'Continue from AniList',
  'Tendances AniList': 'Trending on AniList',
  'Live': 'Live',
  'Chargement des films et séries…': 'Loading films and series…',
  'Précédent': 'Previous',
  'Suivant': 'Next',
  'Tout le streaming,\nsans abonnement.':
      'All your streaming,\nno subscription.',
  'Films, séries et live TV réunis dans une interface lisible.':
      'Films, series and live TV in one place.',
  'Nouvelle série': 'New series',
  'Nouveau film': 'New film',
  'Regarder': 'Watch',
  'Plus d’infos': 'More info',
  'EN DIRECT': 'LIVE',
  'À VENIR': 'UPCOMING',
  'Reprendre, suivre et retrouver': 'Resume, follow and find again',
  'Statistiques': 'Statistics',
  'Liste indisponible': 'List unavailable',
  'Ta liste est encore vide': 'Your list is still empty',
  'Tes séries suivies et tes lectures en cours apparaîtront ici.':
      'The series you follow and what you are watching will show up here.',
  'Séries suivies': 'Followed series',
  'Historique': 'History',
  'Série suivie': 'Followed series',
  'Supprimer de l’historique': 'Remove from history',
  'Nouveaux épisodes': 'New episodes',
  'Depuis ta dernière lecture': 'Since you last watched',
  'Actualiser': 'Refresh',
  'Scan indisponible': 'Check unavailable',
  'Aucun nouvel épisode détecté': 'No new episode',
  'Le scan n’a rien trouvé pour les séries Anime-Sama de ton historique. Si la source est momentanément indisponible, réessaie dans un instant. Le scan relit le même historique que FreeFlix CLI.': 'Nothing new for the Anime-Sama series of your history. If the source is down, try again in a moment. The history is the one of FreeFlix CLI.',
  'Le scan vérifie les séries Anime-Sama de l’historique partagé avec le terminal.':
      'Checks the Anime-Sama series of the history shared with the terminal.',
  'Session de lecture introuvable. Reviens à la fiche pour relancer.':
      'Playback session not found. Go back to the title and start again.',
  'Aucune sortie audio disponible : lecture sans le son.':
      'No audio output: playing without sound.',
  'Aucun lecteur disponible pour ce média.':
      'No player available for this title.',
  'Lancement…': 'Starting…',
  'Recherche d’un lecteur disponible…': 'Looking for a working player…',
  'Ouverture…': 'Opening…',
  'Le flux ne démarre pas.': 'The stream does not start.',
  'Chargement de l’épisode…': 'Loading the episode…',
  'Capture impossible : aucune image reçue.':
      'Screenshot failed: no picture received.',
  'Sous-titres indisponibles pour cette lecture.':
      'No subtitles for this video.',
  'Aucun sous-titre trouvé pour ce titre.':
      'No subtitles found for this title.',
  'Sous-titres': 'Subtitles',
  'Fermer': 'Close',
  'Désactiver les sous-titres': 'Turn subtitles off',
  'Sous-titres désactivés.': 'Subtitles off.',
  'Lecture…': 'Playing…',
  'Lecture impossible': 'Cannot play',
  'Erreur inconnue.': 'Unknown error.',
  'Lecteur suivant': 'Next player',
  'Rétablir le son (M)': 'Unmute (M)',
  'Couper le son (M) · flèches ↑↓ pour le volume':
      'Mute (M) · ↑↓ keys for the volume',
  'Aucun épisode suivant.': 'No next episode.',
  'Auto (par défaut)': 'Auto (default)',
  'Sans audio': 'No audio',
  'Liste de lecture': 'Playlist',
  'Aucun épisode dans la file.': 'No episode in the list.',
  'En cours de lecture': 'Now playing',
  'Piste audio': 'Audio track',
  'Aucune piste audio détectée.': 'No audio track found.',
  'Adaptatif, suit la connexion': 'Adapts to your connection',
  'Qualité vidéo': 'Video quality',
  'Espace / K': 'Space / K',
  'Lecture ou pause': 'Play or pause',
  'Reculer de 10 s': 'Back 10 s',
  'Avancer de 10 s': 'Forward 10 s',
  'Volume + / −': 'Volume + / −',
  'Couper le son': 'Mute',
  'Plein écran': 'Full screen',
  'Échap': 'Esc',
  'Quitter le plein écran ou la miniature':
      'Leave full screen or the mini player',
  'Épisode suivant': 'Next episode',
  'Capture d’écran': 'Screenshot',
  'Raccourcis clavier': 'Keyboard shortcuts',
  'Chargement…': 'Loading…',
  'Qualité vidéo (Q)': 'Video quality (Q)',
  'QUALITÉ': 'QUALITY',
  'Mise en cache…': 'Buffering…',
  'Reculer de 10 s (←)': 'Back 10 s (←)',
  'Avancer de 10 s (→)': 'Forward 10 s (→)',
  'Épisode suivant (N)': 'Next episode (N)',
  'Liste de lecture (P)': 'Playlist (P)',
  'Piste audio (A)': 'Audio track (A)',
  'Capture d’écran (S)': 'Screenshot (S)',
  'Réduire en miniature': 'Mini player',
  'Recherche de sous-titres…': 'Looking for subtitles…',
  'Sous-titres (C)': 'Subtitles (C)',
  'Quitter le plein écran (Échap)': 'Leave full screen (Esc)',
  'Plein écran (F)': 'Full screen (F)',
  'Agrandir': 'Expand',
  'Pause (Espace)': 'Pause (Space)',
  'Lecture (Espace)': 'Play (Space)',
  'Sélectionne au moins un fournisseur.': 'Select at least one source.',
  'Recherche': 'Search',
  'Films, séries et animes': 'Films, series and anime',
  'Un film, une série, un anime…': 'A film, a series, an anime…',
  'Choisir les sources': 'Choose the sources',
  'Aucun': 'None',
  'Tout': 'All',
  'Seuls les fournisseurs cochés sont interrogés.':
      'Only the ticked sources are searched.',
  'Recherches récentes': 'Recent searches',
  'Le moteur n’a pas répondu': 'The search did not answer',
  'Que veux-tu regarder ?': 'What do you want to watch?',
  'Tape un titre : les résultats arrivent pendant que tu écris.':
      'Type a title: results show up as you write.',
  'Aucun résultat': 'No result',
  'Tous': 'All',
  'Aucun fournisseur sélectionné': 'No source selected',
  'Aucun résultat avec ces filtres': 'No result with these filters',
  'Sélectionne au moins un fournisseur pour afficher les résultats.':
      'Select at least one source to see results.',
  'Change le type de contenu ou réactive un fournisseur dans la liste ci-dessus.':
      'Change the type or enable another source in the list above.',
  'Plus de résultats HiAnime': 'More HiAnime results',
  'Colle un token personnel AniList avant de tester.':
      'Paste a personal AniList token first.',
  'Token AniList supprimé.': 'AniList token removed.',
  'Réglages': 'Settings',
  'Lecture, sous-titres et téléchargements':
      'Languages, playback and downloads',
  'Réglages indisponibles': 'Settings unavailable',
  'Qualité de téléchargement': 'Download quality',
  'Quand la qualité choisie est disponible dans le flux, le téléchargement démarre directement avec. Sinon le choix est proposé.': 'Downloads start directly in this quality when it exists. Otherwise you choose.',
  'Compte AniList': 'AniList account',
  'Connecte ton compte pour afficher ta liste « En cours » sur l’accueil et synchroniser ta progression AniList. Le token reste local dans progress.json, partagé avec le terminal, et n’est jamais journalisé.': 'Connect your account to see your “Watching” list on the home page and sync your progress. The token stays on this device, shared with the terminal version, and is never logged.',
  'Token AniList': 'AniList token',
  'Token enregistré — colle un nouveau token pour le remplacer':
      'Token saved — paste a new one to replace it',
  'Colle ton token personnel AniList': 'Paste your personal AniList token',
  'Enregistrer et tester': 'Save and test',
  'Supprimer le token': 'Remove the token',
  'Lire {0}': 'Play {0}',
  'Voir la fiche': 'See the page',
  'Introuvables sur AniList, à ajouter à la main : {0}':
      'Not found on AniList, add them by hand: {0}',
  'Téléchargement de la mise à jour : {0} %': 'Downloading the update: {0}%',
  'Mettre à jour': 'Update',
  'Redémarrer FreeFlix CLI App': 'Restart FreeFlix CLI App',
  'Mise à jour impossible : {0}': 'Update failed: {0}',
  'La mise à jour n’a pas été installée.': 'The update was not installed.',
  'Mise à jour installée.': 'Update installed.',
  'Autorise FreeFlix CLI App à installer des applications, reviens ici et appuie encore : rien ne sera retéléchargé.': 'Allow FreeFlix CLI App to install applications, come back here and press again: nothing will be downloaded twice.',
  'Suis l’installateur pour terminer.': 'Follow the installer to finish.',
  '{0} titres récupérés.': '{0} titles added.',
  '{0} titre récupéré.': '{0} title added.',
  'Rien de nouveau : cet appareil était déjà à jour.':
      'Nothing new: this device was already up to date.',
  'Écrit dans {0}. Envoie ce fichier sur l’autre appareil, puis ouvre-le depuis ces mêmes réglages.': 'Saved in {0}. Send this file to the other device, then open it there from the same settings.',
  'Sans accès aux fichiers, l’historique ne peut être écrit.':
      'Without access to the files, the history cannot be written.',
  'Récupérer un fichier': 'Load a file',
  'Enregistrer dans un fichier': 'Save to a file',
  'Reprends sur le PC ce que tu as commencé sur le téléphone, et l’inverse. Les deux historiques sont réunis, rien n’est perdu. Le fichier ne contient pas ton compte AniList.': 'Pick up on the computer what you started on the phone, and the other way round. Both histories are put together, nothing is lost. The file does not hold your AniList account.',
  'Historique sur plusieurs appareils': 'History on several devices',
  'Le match commence à {0}.': 'The match starts at {0}.',
  '{0} : sortie prévue maintenant.': '{0}: due now.',
  'Ne plus me prévenir': 'Stop the reminder',
  'Me prévenir': 'Remind me',
  'Animes pour toi': 'Anime for you',
  'Mise à jour': 'Update',
  'Pour toi': 'For you',
  'Recherche sur une autre source…': 'Looking on another source…',
  'Le champ est masqué. Le token est écrit dans progress.json sous la clé anilist_token, sans modifier les autres clés.': 'The field is hidden. The token is written to progress.json under anilist_token, without changing anything else.',
  'Synchronisation': 'Sync',
  'Partagé avec le terminal': 'Shared with the terminal',
  'Historique, reprise, langue et qualité sont écrits dans le même fichier que FreeFlix CLI.': 'History, resume points, languages and quality are kept in the same file as FreeFlix CLI.',
  'Vérifie les séries Anime-Sama de ton historique partagé et signale les épisodes sortis depuis ta dernière lecture.': 'Checks the Anime-Sama series of your history and tells which episodes came out since you last watched.',
  'Voir les nouveaux épisodes': 'See new episodes',
  'Sources': 'Sources',
  'Recherche, saisons, VF/VOSTFR': 'French anime, dubbed or subtitled',
  'Films, séries, saisons': 'French films and series',
  'Films, séries, épisodes': 'French films and series',
  'Animes VO sub/dub': 'English anime, sub or dub',
  'Sous-titré anglais': 'English subtitles',
  'Doublé anglais': 'English dub',
  'Animes VF/VOSTFR': 'French anime, dubbed or subtitled',
  'Films et séries EN via Cinemeta': 'English films and series',
  'Application': 'App',
  'Lecteur': 'Player',
  'media_kit · libmpv · HLS/MP4 · sous-titres':
      'media_kit · libmpv · HLS/MP4 · subtitles',
  'Terminal': 'Terminal',
  'FreeFlix CLI reste un client officiel':
      'FreeFlix CLI is still an official client',
  'Gratuit, sans pub, sans compte': 'Free, no ads, no account',
  'La gratuité est l’essence du projet':
      'Being free is what the project is about',
  'Version': 'Version',
  'Desktop d’abord': 'Desktop first',
  'État AniList indisponible': 'AniList status unavailable',
  'Le moteur Rust n’a pas répondu. Réessaie dans un instant.':
      'The engine did not answer. Try again in a moment.',
  'Les animes en cours peuvent apparaître sur l’accueil.':
      'The anime you are watching can show up on the home page.',
  'Token enregistré, non validé': 'Token saved, not validated',
  'Aucun compte AniList connecté': 'No AniList account connected',
  'Accueil': 'Home',
  'Le cinéma, sans abonnement.': 'Cinema, no subscription.',
  'Hors ligne': 'Offline',
  'Activité partagée avec le terminal': 'Activity shared with the terminal',
  'Statistiques indisponibles': 'Statistics unavailable',
  'Aucune statistique pour le moment': 'No statistics yet',
  'Regarde un épisode dans l’application ou dans FreeFlix CLI : les deux clients partagent le même journal de visionnage.': 'Watch an episode in the app or in FreeFlix CLI: both share the same history.',
  'Total': 'Total',
  'Aujourd’hui': 'Today',
  'Cette semaine': 'This week',
  'Ce mois': 'This month',
  'Jours d’affilée': 'Days in a row',
  'Par fournisseur': 'By source',
  'Aucune source enregistrée.': 'No source yet.',
  'Genres favoris': 'Favourite genres',
  'Aucun genre enregistré.': 'No genre yet.',
  'Séries les plus regardées': 'Most watched series',
  'Aucune série enregistrée.': 'No series yet.',
  'Impossible de mettre à jour le suivi : {0}':
      'Could not update your list: {0}',
  'Lecteurs indisponibles : {0}': 'Players unavailable: {0}',
  'Ajouté aux téléchargements : {0}': 'Added to downloads: {0}',
  'Téléchargement impossible : {0}': 'Download failed: {0}',
  'Choisir un lecteur ({0})': 'Choose a player ({0})',
  'Titre original : {0}': 'Original title: {0}',
  'Bande-annonce : {0}': 'Trailer: {0}',
  'Note {0}': 'Rating {0}',
  'Action impossible : {0}': 'Could not do that: {0}',
  'Le fichier « {0} » sera supprimé du disque.':
      'The file “{0}” will be deleted.',
  '{0} en cours': '{0} active',
  'Terminé · {0}/{1}': 'Finished · {0}/{1}',
  'Épisode {0}/{1}': 'Episode {0}/{1}',
  'Épisode {0}': 'Episode {0}',
  'Suppression impossible : {0}': 'Could not delete: {0}',
  'Retrait impossible : {0}': 'Could not remove: {0}',
  'Dernier épisode : {0}': 'Last episode: {0}',
  'Vu {0} → disponible {1}': 'Seen {0} → available {1}',
  'Fenêtre miniature indisponible : {0}': 'Mini player unavailable: {0}',
  'Plein écran indisponible : {0}': 'Full screen unavailable: {0}',
  'Capture enregistrée : {0}': 'Screenshot saved: {0}',
  'Capture impossible : {0}': 'Screenshot failed: {0}',
  'Recherche de sous-titres impossible : {0}': 'Subtitle search failed: {0}',
  'Sous-titres chargés : {0}': 'Subtitles loaded: {0}',
  'Impossible de charger ce sous-titre : {0}':
      'Could not load these subtitles: {0}',
  'Piste {0}': 'Track {0}',
  'Adaptatif · flux actuel {0}p': 'Adaptive · now {0}p',
  'Épisode suivant : {0} (N)': 'Next episode: {0} (N)',
  'Recommandé pour les animes : {0}': 'Recommended for anime: {0}',
  'Recommandé en français : {0}': 'Recommended in French: {0}',
  'Recommandé en VO : {0}': 'Recommended in English: {0}',
  'Rien trouvé pour « {0} ». Vérifie l’orthographe ou essaie un titre plus court.':
      'Nothing found for “{0}”. Check the spelling or try a shorter title.',
  '{0} · en cours…': '{0} · searching…',
  '{0} · échec, réessayer': '{0} · failed, retry',
  'Recherche de « {0} » sur les sources…': 'Searching the sources for “{0}”…',
  'Connecté à AniList en tant que {0}.': 'Connected to AniList as {0}.',
  'AniList : {0}': 'AniList: {0}',
  'Token AniList non supprimé : {0}': 'AniList token not removed: {0}',
  'Réglage non enregistré : {0}': 'Setting not saved: {0}',
  '{0} titres': '{0} titles',
  'Ouverture de {0}…': 'Opening {0}…',
  'Réalisation : {0}': 'Directed by: {0}',
  'Avec : {0}': 'With: {0}',
  'Langues : {0}': 'Languages: {0}',
  'Épisode': 'Episode',
  'Ouvre un film ou une série et choisis « Télécharger ». Les fichiers iront dans {0}.':
      'Open a film or a series and choose “Download”. Files are saved in {0}.',
  '{0} titre': '{0} title',
  '{0} série': '{0} series',
  '{0} séries': '{0} series',
  '{0} série avec un nouvel épisode': '{0} series with a new episode',
  '{0} séries avec un nouvel épisode': '{0} series with a new episode',
  '+{0} épisode': '+{0} episode',
  '+{0} épisodes': '+{0} episodes',
  '{0} · {1} résultat': '{0} · {1} result',
  '{0} · {1} résultats': '{0} · {1} results',
  '{0} résultat pour « {1} »': '{0} result for “{1}”',
  '{0} résultats pour « {1} »': '{0} results for “{1}”',
  'Connecté : {0}': 'Connected: {0}',
  'compte AniList': 'AniList account',
  'L’historique et les réglages sont partagés avec la version terminal.':
      'History and settings are shared with the terminal version.',
  'Langues': 'Languages',
  'Langue de l’application': 'App language',
  'Langue des films, séries et animes': 'Language of films, series and anime',
  'Les menus et les textes.': 'Menus and texts.',
  'Quel que soit le titre choisi, la lecture se fait dans cette langue, depuis les meilleures sources.': 'Whatever title you pick, it plays in this language, from the best sources.',
  'Bienvenue sur FreeFlix CLI App': 'Welcome to FreeFlix CLI App',
  'Deux réglages et c’est parti. Tu pourras les changer à tout moment.':
      'Two choices and you are ready. You can change them at any time.',
  'Dans quelle langue veux-tu regarder ?':
      'Which language do you want to watch in?',
  'Continuer': 'Continue',
  'Commencer à regarder': 'Start watching',
  'Doublé (VF) ou sous-titré français': 'French dub or French subtitles',
  'Voix anglaises, animes doublés ou sous-titrés':
      'English audio, anime dubbed or subtitled',
  'Recherche de la version anglaise…': 'Looking for the English version…',
  'Recherche de la version française…': 'Looking for the French version…',
  'Introuvable en anglais : voici la version française.':
      'Not found in English: here is the French version.',
  'Introuvable en français : voici la version anglaise.':
      'Not found in French: here is the English version.',
  'Regarder en français': 'Watch in French',
  'Regarder en anglais': 'Watch in English',
  'Télécharger la saison': 'Download season',
  'Télécharger {0} épisodes ?': 'Download {0} episodes?',
  'Ils seront téléchargés deux par deux, dans la qualité choisie dans les réglages. Les épisodes déjà présents sont ignorés.': 'They download two at a time, in the quality set in the settings. Episodes you already have are skipped.',
  '{0} épisode ajouté aux téléchargements': '{0} episode added to downloads',
  '{0} épisodes ajoutés aux téléchargements': '{0} episodes added to downloads',
  'Toute la saison est déjà dans les téléchargements.':
      'The whole season is already in your downloads.',
  ' · {0} en attente': ' · {0} waiting',
  '{0} ne répond pas : retour à la qualité précédente.':
      '{0} does not answer: back to the previous quality.',
  'Changement…': 'Switching…',
  'La meilleure qualité du lecteur en cours':
      'Best quality of the current player',
  'Active « Image dans l’image » pour FreeFlix CLI App dans les réglages du téléphone.':
      'Turn on “Picture-in-picture” for FreeFlix CLI App in the phone settings.',
  'Glisse à gauche : luminosité. À droite : volume. De côté : avancer.':
      'Slide on the left: brightness. On the right: volume. Sideways: seek.',
  'La vidéo ne répond plus.': 'The video stopped responding.',
  'Passer en paysage': 'Switch to landscape',
  'Passer en portrait': 'Switch to portrait',
  'En attente de la connexion…': 'Waiting for the connection…',
  'Passer l’intro': 'Skip intro',
  'Passer le résumé': 'Skip recap',
  'Passer le générique': 'Skip credits',
  'Passer l’intro ou le générique': 'Skip the intro or the credits',
  'Programme': 'Schedule',
  'Le sport en direct': 'Live sport',
  'Téléchargés': 'Downloaded',
  'Les sorties de la semaine': 'This week’s releases',
  'Matchs': 'Matches',
  'Pas de connexion : dernier programme connu.':
      'No connection: last known schedule.',
  'Service des matchs injoignable': 'Match service unreachable',
  'Il y a peut-être des matchs aujourd’hui, mais leur source ne répond plus.':
      'There may be matches today, but their source no longer answers.',
  'Programme indisponible': 'Schedule unavailable',
  'Reviens un peu plus tard.': 'Come back a little later.',
  'Aucune sortie annoncée': 'No release announced',
  'Aucun match annoncé': 'No match announced',
  'Rien ce jour-là': 'Nothing that day',
  'Choisis un autre jour ou une autre langue.':
      'Pick another day or another language.',
  '{0} match': '{0} match',
  '{0} matchs': '{0} matches',
  'Demain': 'Tomorrow',
  'Hier': 'Yesterday',
  'En direct': 'Live',
  'À venir': 'Upcoming',
  'Match terminé': 'Finished',
  'Le flux s’ouvre au coup d’envoi.': 'The stream opens at kick-off.',
  'La diffusion est terminée': 'The broadcast is over',
  'La chaîne a coupé le flux de ce match.':
      'The channel has closed the stream of this match.',
  'Le flux ne répond pas': 'The stream is not answering',
  'Sorti': 'Out',
  'Reporté': 'Postponed',
  'Voir tout': 'See all',
  'Lundi': 'Monday',
  'Mardi': 'Tuesday',
  'Mercredi': 'Wednesday',
  'Jeudi': 'Thursday',
  'Vendredi': 'Friday',
  'Samedi': 'Saturday',
  'Dimanche': 'Sunday',
  'Revenir au direct (-{0})': 'Back to live (-{0})',
  'Ceci est le « Secret » du client, pas le jeton. Suis l’étape 2.':
      'This is the client “Secret”, not the token. Follow step 2.',
  'Adresse copiée.': 'Address copied.',
  '1. Crée un client sur AniList : un nom au choix, et cette adresse de redirection.':
      '1. Create a client on AniList: any name, and this redirect address.',
  'Créer le client': 'Create the client',
  'Copier l’adresse de redirection': 'Copy the redirect address',
  '2. Écris ici son « ID », ouvre la page, accepte, puis colle le jeton plus bas.': '2. Type its “ID” here, open the page, accept, then paste the token below.',
  'ID du client': 'Client ID',
  'Obtenir mon jeton': 'Get my token',
  'Reste {0} min': '{0} min left',
  'Source : {0}': 'Source: {0}',
  'Regarder propose les qualités du direct.':
      'Watch offers the qualities of the live stream.',
  'Choisis la qualité': 'Choose the quality',
  'Qualité détectée': 'Detected quality',
  'Aucun match aujourd’hui': 'No match today',
  'Rien n’est annoncé pour l’instant. Les matchs s’afficheront ici dès leur publication.':
      'Nothing is announced for now. Matches will show up here once published.',
  'Voir les animes de la semaine': 'See this week’s anime',
  'Ce match n’est pas encore diffusé': 'This match is not on air yet',
  'Réessaie dans quelques minutes.': 'Try again in a few minutes.',
  '{0} disponible': '{0} is out',
  '{0}, épisode {1} disponible': '{0}, episode {1} is out',
  'Nouveautés de tes séries': 'New in your series',
  'Série suivie : tu seras prévenu des nouvelles sorties.':
      'Followed: you will be told about new releases.',
  '{0} sur {1}': '{0} of {1}',
  'reste {0}': '{0} left',
  '{0} sur {1} terminés, {2} %': '{0} of {1} done, {2} %',
  '{0} Go': '{0} GB',
  '{0} Mo': '{0} MB',
  'Assemblage de la vidéo…': 'Putting the video together…',
  'La meilleure': 'The best',
  'Si un épisode n’a pas cette qualité, la plus proche est prise. Les épisodes déjà présents sont ignorés.': 'If an episode does not have this quality, the closest one is used. Episodes already there are skipped.',
  '{0} vidéo prête': '{0} video ready',
  '{0} vidéos prêtes': '{0} videos ready',
  '{0} film': '{0} film',
  '{0} films': '{0} films',
  '{0} épisode': '{0} episode',
  '{0} épisodes': '{0} episodes',
  'Ce titre n’est plus sur cette source.':
      'This title is no longer on this source.',
  'Recherche de la bonne page…': 'Looking for the right page…',
  'Chercher sur les autres sources': 'Search the other sources',
  'Chaque épisode regardé sera ajouté à ta liste AniList.':
      'Every episode you watch will be added to your AniList list.',
  'Dernier ajout : {0}, épisode {1}': 'Last added: {0}, episode {1}',
  'Automatique': 'Automatic',
  'Recherche d’autres lecteurs…': 'Looking for other players…',
  'Qualité connue au lancement': 'Quality known once started',
  'Vitesse de lecture': 'Playback speed',
  'Normale': 'Normal',
  'Épisode suivant dans {0} s': 'Next episode in {0} s',
  'Voir': 'View',
  'Recherche d’un lecteur…': 'Looking for a player…',
  'Recommandé : {0}': 'Recommended: {0}',
  'Connexion et téléchargements': 'Connection and downloads',
  'Économiser les données': 'Save data',
  'Lecture en 480p au départ, et peu de vidéo chargée d’avance.':
      'Playback starts in 480p, with little video loaded in advance.',
  'Télécharger seulement en Wi-Fi': 'Download on Wi-Fi only',
  'En données mobiles, les téléchargements attendent.':
      'On mobile data, downloads wait.',
  'Téléchargements en même temps': 'Downloads at the same time',
  'Vitesse maximale': 'Maximum speed',
  'Sans limite': 'No limit',
  '{0} Ko/s': '{0} KB/s',
  'Dossier des vidéos': 'Video folder',
  'Utiliser ce dossier': 'Use this folder',
  'Retrouver mes anciennes vidéos': 'Find my older videos',
  'Les prochains téléchargements iront dans {0}':
      'The next downloads will go to {0}',
  'Impossible d’écrire dans ce dossier.': 'This folder cannot be written to.',
  'Aucune autre vidéo dans le dossier.': 'No other video in the folder.',
  '{0} vidéo retrouvée': '{0} video found',
  '{0} vidéos retrouvées': '{0} videos found',
  'Ce mois-ci : environ {0} en lecture, {1} en téléchargement.':
      'This month: about {0} watched, {1} downloaded.',
  '{0} libres': '{0} free',
  'En attente du Wi-Fi, comme choisi dans les réglages.':
      'Waiting for Wi-Fi, as chosen in the settings.',
  'Tout mettre en pause': 'Pause all',
  'Tout reprendre': 'Resume all',
  'Supprimer l’épisode vu ({1})': 'Delete the watched episode ({1})',
  'Supprimer les {0} épisodes vus ({1})':
      'Delete the {0} watched episodes ({1})',
  'Supprimer ce qui a été vu ?': 'Delete what has been watched?',
  'Télécharger en premier': 'Download first',
  'Vu': 'Watched',
  '{0}, environ {1}': '{0}, about {1}',
  'Environ {0} en tout, {1} libres.': 'About {0} in total, {1} free.',
  'Même volume partout': 'Same volume everywhere',
  'Les voix faibles montent, les bruits forts baissent.':
      'Quiet voices go up, loud noises go down.',
  'Moins': 'Less',
  'Plus': 'More',
  'Taille': 'Size',
  'Décalage': 'Delay',
  '{0} sources': '{0} sources',
  'Tu voulais peut-être dire': 'Did you mean',
  'Tu as la dernière version connue.': 'You have the latest known version.',
  'La version {0} est disponible.': 'Version {0} is available.',
  'Télécharger la mise à jour': 'Download the update',
  'Voir les nouveautés': 'See what is new',
  'Chercher une mise à jour': 'Look for an update',
  'Signaler un problème': 'Report a problem',
  'État de la lecture': 'Playback details',
  'Soutenir FreeFlix': 'Support FreeFlix',
  'Faire un don': 'Donate',
  'FreeFlix est gratuit et sans publicité. Pour soutenir le projet, contacte l’administrateur du groupe WhatsApp.':
      'FreeFlix is free and without ads. To support the project, contact the administrator of the WhatsApp group.',
  'Le lien ne s’ouvre pas ici. Ouvre-le sur ton téléphone :':
      'The link does not open here. Open it on your phone:',
  'Rapport copié, sans donnée personnelle. Colle-le dans la page qui s’ouvre et décris le problème.': 'Report copied, without personal data. Paste it in the page that opens and describe the problem.',
  'Télécharger aussi les sous-titres': 'Download the subtitles too',
  'Rangés à côté de la vidéo, dans la langue de l’application.':
      'Kept beside the video, in the language of the application.',
  'Les chaînes du monde en direct': 'Live channels from around the world',
  '{0} chaîne en direct': '{0} live channel',
  '{0} chaînes en direct': '{0} live channels',
  '{0} source': '{0} source',
  '{0} chaîne': '{0} channel',
  '{0} chaînes': '{0} channels',
  '{0} chaîne affichée': '{0} channel shown',
  '{0} chaînes affichées': '{0} channels shown',
  'Rechercher une chaîne, un réseau, un pays…':
      'Search a channel, network or country…',
  'Toutes': 'All',
  'Favoris': 'Favorites',
  'Tous les pays': 'All countries',
  'Tous les réseaux': 'All networks',
  'Réinitialiser': 'Reset',
  'Aucune chaîne trouvée': 'No channel found',
  'Aucune chaîne en favori': 'No favorite channel',
  'Ajoute des chaînes avec l’étoile pour les retrouver ici.':
      'Add channels with the star to find them here.',
  'Essaie un autre filtre ou une autre recherche.':
      'Try another filter or search.',
  'Aucune chaîne disponible': 'No channel available',
  'Le catalogue Live TV est vide pour le moment.':
      'The Live TV catalogue is empty for now.',
  'Chaînes Live TV indisponibles': 'Live TV channels unavailable',
  'Pas de connexion : dernières chaînes connues.':
      'No connection: last known channels.',
  'Ajouter aux favoris': 'Add to favorites',
  'Retirer des favoris': 'Remove from favorites',
  'Aucune source pour cette chaîne.': 'No source for this channel.',
  'Aucun flux disponible pour cette chaîne.':
      'No stream available for this channel.',
  'Effacer': 'Clear',
  '2. Écris ici son « ID », ouvre la page, accepte et copie la clé. Reviens et appuie sur « Coller et connecter ».': '2. Type its "ID" here, open the page, accept and copy the key. Come back and press "Paste and connect".',
  'Application Fichiers, dossier FreeFlix CLI App':
      'Files application, FreeFlix CLI App folder',
  'Afficher la suite': 'Show more',
  'Affiches et morceaux gardés pour aller vite : {0}.':
      'Posters and pieces kept to go faster: {0}.',
  'Ajouter à ma liste': 'Add to my list',
  'Ajouté à ta liste.': 'Added to your list.',
  'AniList ne répond pas pour le moment.':
      'AniList is not answering right now.',
  'Animes en anglais, sous-titrés ou doublés':
      'Anime in English, subbed or dubbed',
  'Annuler ce téléchargement ?': 'Cancel this download?',
  'Année': 'Year',
  'Aucun nouvel épisode pour tes séries. Ajoute une série à ta liste pour être prévenu.':
      'No new episode for your series. Add a series to your list to be told.',
  'Aucune application pour ouvrir ce dossier.': 'No app can open this folder.',
  'Avec ton compte, ta liste « En cours » s’affiche sur l’accueil et les épisodes regardés s’y ajoutent tout seuls. Ta clé reste sur cet appareil.': 'With your account, your "Watching" list shows on the home page and watched episodes are added by themselves. Your key stays on this device.',
  'Bande-annonce': 'Trailer',
  'Blanc': 'White',
  'Cache vidé. Tes vidéos et ton historique sont intacts.':
      'Cache cleared. Your videos and your history are untouched.',
  'Carte mémoire': 'Memory card',
  'Ce dossier n’a pas pu être créé.': 'This folder could not be created.',
  'Ce fichier ne peut pas être partagé d’ici.':
      'This file cannot be shared from here.',
  'Ce fichier n’est plus dans le dossier : il a été déplacé ou supprimé.':
      'This file is no longer in the folder: it was moved or deleted.',
  'Ce que tu as regardé': 'What you watched',
  'Ceci est le « Secret » du client, pas la clé. Suis l’étape 2.':
      'This is the client "Secret", not the key. Follow step 2.',
  'Change le type, l’année ou le genre choisi au-dessus.':
      'Change the type, year or genre chosen above.',
  'Chercher dans l’historique': 'Search the history',
  'Choisir': 'Select',
  'Choisir ce dossier': 'Choose this folder',
  'Choisir le dossier': 'Choose the folder',
  'Choisir plusieurs': 'Select several',
  'Clé AniList': 'AniList key',
  'Clé enregistrée : colle une autre clé pour la remplacer':
      'Key saved: paste another one to replace it',
  'Clé enregistrée, mais refusée': 'Key saved, but refused',
  'Colle d’abord ta clé AniList.': 'Paste your AniList key first.',
  'Colle ici la clé donnée par AniList': 'Paste the key given by AniList here',
  'Coller et connecter': 'Paste and connect',
  'Compte AniList déconnecté.': 'AniList account disconnected.',
  'Connecter': 'Connect',
  'Continuer le téléchargement': 'Keep downloading',
  'Copie d’abord la clé sur la page AniList.':
      'First copy the key on the AniList page.',
  'Copié : colle-le où tu veux.': 'Copied: paste it where you want.',
  'Couleur': 'Color',
  'Couleur des sous-titres': 'Subtitle color',
  'Créer': 'Create',
  'Dans le même genre': 'More like this',
  'De A à Z': 'A to Z',
  'Demander à chaque fois': 'Ask every time',
  'Disque {0}': 'Drive {0}',
  'Documents': 'Documents',
  'Dossier habituel': 'Usual folder',
  'Dossier personnel': 'Home folder',
  'Dossier précédent': 'Previous folder',
  'Décalage du son': 'Sound delay',
  'Déconnecter': 'Disconnect',
  'Déverrouiller': 'Unlock',
  'Effacer les recherches': 'Clear searches',
  'Effacer les recherches ?': 'Clear searches?',
  'Effacer l’historique': 'Clear history',
  'Effacer tout l’historique ?': 'Clear the whole history?',
  'Films et séries en anglais': 'Films and series in English',
  'Films à voir': 'Films to watch',
  'Fin de la vidéo': 'End of the video',
  'Fond derrière les sous-titres': 'Background behind subtitles',
  'Fond sombre': 'Dark background',
  'FreeFlix CLI App ne peut pas écrire dans ce dossier.':
      'FreeFlix CLI App cannot write in this folder.',
  'Genre': 'Genre',
  'Grande': 'Large',
  'Historique effacé.': 'History cleared.',
  'Il n’y a sûrement pas assez de place : choisis une qualité plus légère ou libère le disque.': 'There is probably not enough room: choose a lighter quality or free some space.',
  'Jamais': 'Never',
  'Jaune': 'Yellow',
  'Je te conseille « {0} » sur FreeFlix CLI App.': 'I recommend "{0}" on FreeFlix CLI App.',
  'Les reprises et les épisodes vus sont oubliés. Ta liste et tes téléchargements restent.': 'Resume points and watched episodes are forgotten. Your list and your downloads stay.',
  'Les titres déjà cherchés ne seront plus proposés.':
      'Titles already searched will no longer be suggested.',
  'Les épisodes sortis pour tes séries suivies et celles que tu as commencées.':
      'Episodes released for the series you follow and those you started.',
  'Lire la suite': 'Read more',
  'Logiciel libre': 'Free software',
  'Marquer comme non vu': 'Mark as unwatched',
  'Marquer comme vu': 'Mark as watched',
  'Mettre en pause dans': 'Pause in',
  'Minuterie de sommeil': 'Sleep timer',
  'Non terminés': 'Unfinished',
  'Nouveau dossier': 'New folder',
  'Numéro ou nom de l’épisode': 'Episode number or name',
  'Obtenir ma clé': 'Get my key',
  'Options': 'Options',
  'Ouvrir': 'Open',
  'Ouvrir le dossier': 'Open the folder',
  'Où ranger les vidéos ?': 'Where should videos go?',
  'Partager': 'Share',
  'Pas de connexion : voici le dernier catalogue connu.':
      'No connection: here is the last known catalogue.',
  'Pas d’autre dossier ici.': 'No other folder here.',
  'Petite': 'Small',
  'Plus de résultats': 'More results',
  'Plus lisible sur une image claire.': 'Easier to read on a bright picture.',
  'Qualité au démarrage': 'Starting quality',
  'Recherche des nouveaux épisodes…': 'Looking for new episodes…',
  'Recherche d’un lecteur qui répond…': 'Looking for a player that answers…',
  'Recherches effacées.': 'Searches cleared.',
  'Regarde un film ou un épisode : tes chiffres apparaîtront ici.':
      'Watch a film or an episode: your numbers will show here.',
  'Retirer de ma liste': 'Remove from my list',
  'Retiré de ta liste.': 'Removed from your list.',
  'Récents': 'Recent',
  'Réduire': 'Show less',
  'Supprimer ({0})': 'Delete ({0})',
  'Supprimer la vidéo choisie ?': 'Delete the selected video?',
  'Supprimer les {0} vidéos choisies ?': 'Delete the {0} selected videos?',
  'Taille des sous-titres': 'Subtitle size',
  'Temps passé': 'Time spent',
  'Terminer': 'Done',
  'Tes séries suivies et celles que tu as commencées':
      'The series you follow and those you started',
  'Tes titres suivis et tes lectures en cours apparaîtront ici.':
      'Titles you follow and what you are watching will show here.',
  'Tout choisir': 'Select all',
  'Tout effacer': 'Clear all',
  'Tout marquer comme vu jusqu’ici': 'Mark everything up to here as watched',
  'Trouver un film ou une série': 'Find a film or a series',
  'Très grande': 'Very large',
  'Tu es en données mobiles : ce téléchargement peut coûter cher.':
      'You are on mobile data: this download may be expensive.',
  'Tu es à jour': 'You are up to date',
  'Télécharger quand même': 'Download anyway',
  'Télécharger sans Wi-Fi ?': 'Download without Wi-Fi?',
  'Une qualité choisie ici est prise sans demander. Si la vidéo ne l’a pas, la plus proche en dessous est prise.': 'A quality chosen here is taken without asking. If the video does not have it, the closest one below is taken.',
  'Verrouiller l’écran': 'Lock the screen',
  '{0} images/s, {1} affichées': '{0} pictures/s, {1} shown',
  '{0} images perdues': '{0} pictures lost',
  'décodage par la puce ({0})': 'decoded by the chip ({0})',
  'décodage par le processeur': 'decoded by the processor',
  'Vider le cache': 'Clear the cache',
  'Vidéos': 'Videos',
  'Vérification impossible': 'Could not check',
  'vu {0} sur {1}': 'watched {0} of {1}',
  '{0} % sont déjà là et seront perdus. « Pause » les garde.':
      '{0}% is already there and will be lost. "Pause" keeps it.',
  '{0} min': '{0} min',
  '{0} versions': '{0} versions',
  '{0}/s en tout': '{0}/s in total',
  '« {0} » retiré de l’historique.': '"{0}" removed from the history.',
  '« {0} » retiré de ta liste.': '"{0}" removed from your list.',
  'À la fin d’un épisode, le suivant démarre tout seul.':
      'At the end of an episode, the next one starts by itself.',
  'Épisode suivant automatique': 'Automatic next episode',
  'Nouvel essai automatique dans {0} h.': 'Trying again by itself in {0} h.',
  'Nouvel essai automatique dans {0} min.':
      'Trying again by itself in {0} min.',
  'Connecté à AniList.': 'Connected to AniList.',
  'Token AniList invalide ou AniList injoignable.':
      'Invalid AniList key, or AniList cannot be reached.',
  'Aucun token AniList configuré.': 'No AniList key yet.',
  'Aucun lecteur ne donne ce fichier pour le moment.':
      'No player gives this file right now.',
  'Ce fichier a disparu ou est abîmé : relance-le pour le réparer.':
      'This file is gone or damaged: start it again to repair it.',
  'Disque plein : libère de la place puis réessaie.':
      'Disk full: free some space, then try again.',
  'Dossier de téléchargement inaccessible.':
      'The download folder cannot be reached.',
  'Erreur interne du téléchargement.': 'Internal download error.',
  'Impossible d\'écrire dans le dossier de téléchargement.':
      'Cannot write in the download folder.',
  'La source met trop de temps à répondre.':
      'The source takes too long to answer.',
  'Le fichier téléchargé est vide ou abîmé.':
      'The downloaded file is empty or damaged.',
  'Le lien a expiré. Supprime cette tâche et relance le téléchargement depuis la fiche.': 'The link has expired. Delete this download and start it again from its page.',
  'Le serveur est injoignable pour le moment.':
      'The server cannot be reached right now.',
  'Le serveur met trop de temps à répondre.':
      'The server takes too long to answer.',
  'Le téléchargement n\'a pas pu se terminer.':
      'The download could not finish.',
  'Tâche de téléchargement introuvable.': 'Download not found.',
  'URL de téléchargement invalide.': 'Invalid download address.',
  'assemblage de la vidéo incomplet': 'The video could not be put together.',
  'ce flux est en direct : il ne peut pas être téléchargé':
      'This is a live stream: it cannot be downloaded.',
  'ce lecteur ne propose aucune vidéo': 'This player offers no video.',
  'cette vidéo est protégée : essaie un autre lecteur':
      'This video is protected: try another player.',
  'cette vidéo est vide': 'This video is empty.',
  'hors ligne': 'Offline',
  'la connexion s\'est arrêtée': 'The connection stopped.',
  'la connexion s\'est arrêtée avant la fin':
      'The connection stopped before the end.',
  'le lecteur ne répond pas': 'The player is not answering.',
  'le lien ne mène pas à une vidéo': 'The link does not lead to a video.',
  'le serveur ne répond pas': 'The server is not answering.',
  'lien vidéo invalide': 'Invalid video link.',
};
