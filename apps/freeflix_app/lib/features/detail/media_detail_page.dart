import 'dart:async';
import 'dart:io' show File;
import 'dart:math' as math;

import 'package:flutter/foundation.dart' show listEquals;
import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../design/smooth_scroll.dart';
import '../../app/router.dart';
import '../../core/device.dart';
import '../../core/bitrate.dart';
import '../../core/i18n.dart';
import '../../design/touches.dart';
import '../../design/poster_flight.dart';
import '../../core/shelf.dart';
import '../../core/download_choices.dart';
import '../../core/link_ahead.dart';
import '../../core/live_players.dart';
import '../../core/local_episodes.dart';
import '../../core/local_pages.dart';
import '../../core/error_text.dart';
import '../../design/poster.dart';
import '../../core/download_names.dart';
import '../../core/anilist_link.dart' show openInBrowser;
import '../../core/facts.dart';
import '../../core/folders.dart' show shareText;
import '../../core/network.dart';
import '../../core/next_season.dart';
import '../../core/prefs.dart';
import '../../design/rail.dart';
import '../../src/rust/api/for_you.dart';
import '../../core/preload.dart';
import '../../src/rust/api/elsewhere.dart';
import '../../src/rust/api/known_pages.dart';
import '../../core/sizes.dart';
import '../../core/titles.dart' show plain;
import '../../src/rust/api/schedule.dart';
import '../../src/rust/api/search.dart';
import '../../core/schedule.dart';
import '../../core/broadcasters.dart';
import '../schedule/match_reminder.dart';
import 'download_sheet.dart';
import 'live_player_list.dart';
import 'match_header.dart';
import '../search/search_page.dart' show sameTitle, searchRequest;
import '../../core/releases.dart';
import '../../design/ambient.dart';
import '../../design/columns.dart';
import '../../design/download_mark.dart';
import '../../design/tokens.dart';
import '../../core/platform_folders.dart';
import '../../core/playback_session.dart';
import '../../core/series_memory.dart';
import '../../core/start_quality.dart';
import '../../core/watching.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/downloads.dart';
import '../../src/rust/api/language.dart';
import '../../src/rust/api/media.dart';
import '../../src/rust/api/state.dart';

export 'match_header.dart' show MatchDetails;

class MediaDetailPage extends StatefulWidget {
  const MediaDetailPage({
    super.key,
    required this.source,
    required this.url,
    required this.kind,
    required this.title,
    required this.image,
    this.match = const MatchDetails(),
    this.autoplay = false,
    this.keepSource = false,
  });

  final String source;
  final String url;
  final String kind;
  final String title;
  final String image;
  final MatchDetails match;

  /// Start the playback as soon as the page is ready.
  final bool autoplay;

  /// Open this very page, even in another language than the chosen one: a
  /// series already being watched stays where it is.
  final bool keepSource;

  @override
  State<MediaDetailPage> createState() => _MediaDetailPageState();
}

class _MediaDetailPageState extends State<MediaDetailPage> {
  MediaDetail? _detail;
  bool _loading = true;
  String? _error;

  late String _source = widget.source;
  late String _url = widget.url;
  late bool _languageChecked = widget.keepSource;
  String _loadingMessage = '';

  /// Season number to open, kept from one language to the other.
  int? _wantedSeason;

  SeasonRef? _selectedSeason;
  SeasonDetail? _season;
  bool _seasonLoading = false;
  String? _seasonError;
  int _languageIndex = 0;
  String? _playerLanguage;
  bool _busy = false;
  bool _following = false;
  bool _autoplayed = false;

  /// A film marked or played to its end.
  bool _filmWatched = false;
  List<MediaCard> _similar = const [];

  /// Episodes shown at once in a long season.
  static const _slice = 50;
  int? _sliceShown;
  final _episodeSearch = TextEditingController();

  /// Every step of the opening shares the same patience: added up, they went
  /// over three minutes.
  final _opening = Stopwatch();

  Duration _upTo(int seconds) {
    final left = 75 - _opening.elapsed.inSeconds;
    return Duration(seconds: left.clamp(6, seconds));
  }

  @override
  void dispose() {
    _lookAheadTimer?.cancel();
    _downloadTimer?.cancel();
    _matchTimer?.cancel();
    _downloads.dispose();
    _episodeSearch.dispose();
    _mainFocus.dispose();
    _titleGone.dispose();
    super.dispose();
  }

  bool _showPlayerList = false;
  HistoryEntry? _lastWatched;
  Map<String, ResumeInfo> _progress = const {};
  late MatchDetails _match;
  Timer? _matchTimer;
  bool _matchRefreshing = false;

  @override
  void initState() {
    super.initState();
    _match = widget.match;
    if (widget.kind == 'live' && _match.isEmpty) {
      unawaited(_findMatchDetails());
    }
    if (widget.kind == 'live') {
      // A match on air moves: its score is looked at again while it is shown.
      _matchTimer = Timer.periodic(const Duration(seconds: 30), (_) {
        if (!mounted || !(ModalRoute.of(context)?.isCurrent ?? false)) return;
        if (!_match.hasTeams) return;
        final now = DateTime.now();
        if (_match.isOver(now)) {
          // The match is over: the score leaves the page.
          _matchTimer?.cancel();
          _matchTimer = null;
          setState(() {});
          return;
        }
        if (_match.isUpcoming(now)) {
          // The kick-off turns it into a live match to follow.
          setState(() {});
          return;
        }
        unawaited(_refreshMatchDetails());
      });
    }
    if (widget.kind != 'live') _followDownloads();
    _load();
  }

  /// What is on this device, to mark it on the buttons.
  final _downloads = ValueNotifier(DownloadIndex());
  List<DownloadJob> _jobs = const [];
  Timer? _downloadTimer;

  void _followDownloads() {
    // A file deleted by another application loses its mark too.
    unawaited(checkDownloads().catchError((_) {}).then((_) => _readJobs()));
    _downloadTimer = Timer.periodic(const Duration(seconds: 1), (timer) {
      if (watching.value || !(ModalRoute.of(context)?.isCurrent ?? false)) {
        return;
      }
      // Nothing moves: a look now and then is enough.
      final moving = _jobs.any(
        (job) => const {'running', 'queued', 'pausing'}.contains(job.status),
      );
      if (moving || timer.tick % 5 == 0) unawaited(_readJobs());
    });
  }

  Future<void> _readJobs() async {
    try {
      final jobs = await downloadJobs();
      if (!mounted || listEquals(jobs, _jobs)) return;
      _jobs = jobs;
      _downloads.value = DownloadIndex(jobs);
      await _linkKnown();
    } catch (_) {
      // Only marks.
    }
  }

  /// Those of the older versions do not say their page: this one is theirs,
  /// and they enter the history from now on.
  Future<void> _linkKnown() async {
    final found = <String, LocalPage>{};
    void look(LocalPage page, DownloadName name) {
      final job = _downloads.value.of(page, name, sure: _sureSeason);
      if (job == null || LocalPages.of(job.id) != null) return;
      final source = sourceOf(job.source, job.image);
      if (source.isEmpty || source == _source) found[job.id] = page;
    }

    if (_detail == null || _kind == 'live') return;
    if (_isSeries) {
      for (final episode in _episodes) {
        look(_episodePage(episode), _episodeName(_seasonTitle, episode.title));
      }
    } else {
      look(_filmPage, _filmName);
    }
    await _link(found);
  }

  Future<void> _link(Map<String, LocalPage> pages) async {
    if (pages.isEmpty) return;
    await LocalPages.link(pages);
    if (mounted) _downloads.value = DownloadIndex(_jobs);
  }

  String get _seasonTitle =>
      _season?.title ?? _selectedSeason?.title ?? 'Saison';

  /// "Saison 1" and "Saison 1hs" give the same file names: nothing says then
  /// which one an older download belongs to.
  bool get _sureSeason {
    if (!_isSeries) return true;
    final asked = (_detail, _seasonTitle);
    if (asked != _sureFor) {
      final wanted = _episodeName(_seasonTitle, 'Episode 1').folder;
      final same = (_detail?.seasons ?? const <SeasonRef>[]).where(
        (one) => _episodeName(one.title, 'Episode 1').folder == wanted,
      );
      _sureFor = asked;
      _isSure = same.length < 2;
    }
    return _isSure;
  }

  (MediaDetail?, String)? _sureFor;
  bool _isSure = true;

  LocalPage _episodePage(EpisodeOption episode) {
    final groups = _season?.groups ?? const <LanguageEpisodes>[];
    return LocalPage(
      source: _source,
      series: _title,
      season: _seasonTitle,
      episode: episode.title,
      seriesUrl: _url,
      seasonUrl: _selectedSeason?.url ?? _url,
      episodeUrl: episode.url,
      image: _image,
      language: groups.isEmpty
          ? ''
          : groups[_languageIndex.clamp(0, groups.length - 1)].language,
    );
  }

  LocalPage get _filmPage => LocalPage(
    source: _source,
    series: _title,
    season: 'Movie',
    episode: _title,
    seriesUrl: _url,
    seasonUrl: _url,
    episodeUrl: _url,
    image: _image,
    language: _playerLanguage ?? '',
  );

  DownloadJob? _jobOf(EpisodeOption? episode) => episode == null
      ? _downloads.value.of(_filmPage, _filmName)
      : _downloads.value.of(
          _episodePage(episode),
          _episodeName(_seasonTitle, episode.title),
          // Else the season being watched is the likely one.
          sure: _sureSeason || _lastWatched?.seasonTitle == _seasonTitle,
        );

  /// Play the file rather than the site: it starts at once and costs nothing.
  Future<bool> _playFile(DownloadJob? job, LocalPage page) async {
    if (job == null || job.status != 'completed') return false;
    if (!await File(job.path).exists()) {
      unawaited(checkDownloads().catchError((_) {}).then((_) => _readJobs()));
      return false;
    }
    await _link({job.id: page});
    if (!mounted) return true;
    await context.push(localRoute(job));
    if (mounted) await _refreshProgress();
    return true;
  }

  /// The button of a download that exists already.
  Future<void> _openDownload(
    DownloadJob job,
    LocalPage page,
    VoidCallback again,
  ) async {
    if (job.status != 'completed') return appRouter.go('/downloads');
    final chosen = await showModalBottomSheet<String>(
      context: context,
      backgroundColor: Look.surface,
      showDragHandle: true,
      isScrollControlled: true,
      builder: (sheet) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            for (final (index, (value, icon, label)) in [
              ('play', Icons.play_arrow_rounded, tr('Regarder')),
              (
                'again',
                Icons.download_rounded,
                tr('Télécharger une autre qualité'),
              ),
              (
                'remove',
                Icons.delete_outline_rounded,
                tr('Supprimer du disque'),
              ),
            ].indexed)
              ListTile(
                autofocus: index == 0,
                leading: Icon(icon),
                title: Text(label),
                onTap: () => Navigator.pop(sheet, value),
              ),
          ],
        ),
      ),
    );
    if (!mounted) return;
    switch (chosen) {
      case 'play':
        if (!await _playFile(job, page) && mounted) {
          _snack(
            tr(
              'Ce fichier n’est plus dans le dossier : il a été déplacé ou supprimé.',
            ),
          );
        }
      case 'again':
        again();
      case 'remove':
        await _deleteDownload(job);
    }
  }

  Future<void> _deleteDownload(DownloadJob job) async {
    final sure = await showDialog<bool>(
      context: context,
      builder: (dialog) => AlertDialog(
        backgroundColor: Look.surface,
        title: Text(tr('Supprimer le téléchargement ?')),
        content: Text(
          tr('Le fichier « {0} » sera supprimé du disque.', [job.title]),
        ),
        actions: [
          TextButton(
            autofocus: true,
            onPressed: () => Navigator.pop(dialog, false),
            child: Text(tr('Annuler')),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(dialog, true),
            child: Text(tr('Supprimer')),
          ),
        ],
      ),
    );
    if (sure != true) return;
    try {
      await removeDownload(id: job.id, deleteFile: true);
      await LocalPages.forget(job.id);
      await _readJobs();
      if (mounted) _snack(tr('Téléchargement supprimé.'));
    } catch (error) {
      if (mounted) _snack(tr('Action impossible : {0}', [errorText(error)]));
    }
  }

  /// Opened from the home rail, where a live card only carries one logo:
  /// look the event up in the schedule so its detail page gets both teams.
  Future<void> _findMatchDetails() async {
    MatchDetails? found;
    try {
      found = await _lookupMatch(true);
    } catch (_) {
      // The network can still answer.
    }
    if (found == null) {
      try {
        found = await _lookupMatch(false);
      } catch (_) {
        return;
      }
    }
    final match = found;
    if (!mounted || match == null || !_match.isEmpty) return;
    setState(() => _match = match);
  }

  /// The match of the schedule that this page shows, found by its address.
  Future<MatchDetails?> _lookupMatch(bool cached) async {
    final matches = await sportMatches(cached: cached)
        .timeout(Duration(seconds: cached ? 3 : 10));
    final wanted = _url.split(',').where((part) => part.isNotEmpty).toSet();
    SportMatch? found;
    for (final match in matches) {
      final ids = match.url.split(',').where((part) => part.isNotEmpty);
      if (match.url == _url || ids.any(wanted.contains)) {
        found = match;
        break;
      }
    }
    if (found == null) return null;
    return MatchDetails(
      homeTeam: found.home,
      awayTeam: found.away,
      homeLogo: found.homeLogo,
      awayLogo: found.awayLogo,
      championship: found.championship,
      channels: found.channels.join(' · '),
      start: found.start,
      end: found.end,
      homeScore: found.homeScore,
      awayScore: found.awayScore,
    );
  }

  /// The score of the match on air is given again as the page stays open.
  Future<void> _refreshMatchDetails() async {
    if (_matchRefreshing) return;
    _matchRefreshing = true;
    try {
      final found = await _lookupMatch(false);
      if (!mounted || found == null) return;
      setState(() => _match = found);
    } catch (_) {
      // The last score stays on screen.
    } finally {
      _matchRefreshing = false;
    }
  }

  static bool _isEmpty(MediaDetail detail) =>
      detail.players.isEmpty && detail.seasons.isEmpty;

  /// A page kept in the list or the history may have moved, been removed, or
  /// only show a notice. The title is then looked for on the same source.
  Future<MediaDetail> _openPage() async {
    Object failure;
    try {
      final detail = await Preload.open(_source, _url).timeout(_upTo(40));
      if (!_isEmpty(detail) || widget.kind == 'live') return detail;
      failure = tr('Ce titre n’est plus sur cette source.');
    } on TimeoutException {
      rethrow;
    } catch (error) {
      if (widget.kind == 'live') rethrow;
      failure = error;
    }
    // An address of GoldenMS is the number of the title: it never moves.
    if (_searchedAgain || !mounted || _source == 'GoldenMS') throw failure;
    _searchedAgain = true;
    setState(() => _loadingMessage = tr('Recherche de la bonne page…'));
    try {
      final hits = await searchSource(
        query: seriesName(widget.title),
        source: _source,
        full: false,
      ).timeout(_upTo(20));
      final hit = sameTitle(hits, widget.title);
      if (hit != null && hit.url != _url) {
        final detail = await openMedia(
          source: _source,
          url: hit.url,
        ).timeout(_upTo(40));
        if (!_isEmpty(detail)) {
          _url = hit.url;
          unawaited(_repairFollowed());
          return detail;
        }
      }
    } catch (_) {
      // The first failure says more.
    } finally {
      _loadingMessage = '';
    }
    throw failure;
  }

  /// The list keeps the page that works.
  Future<void> _repairFollowed() async {
    try {
      if (!await isFollowed(provider: _source, seriesTitle: widget.title)) {
        return;
      }
      await setFollowed(
        provider: _source,
        seriesTitle: widget.title,
        seriesUrl: _url,
        seasonUrl: _url,
        image: _image,
        kind: _kind == 'movie' ? 'movie' : '',
        followed: true,
      );
    } catch (_) {
      // Repaired another time.
    }
  }

  bool _searchedAgain = false;

  /// Ask the source again, the page staying in place.
  Future<void> _refresh() async {
    if (_busy || _detail == null) return;
    _opening
      ..reset()
      ..start();
    try {
      final detail = await _openPage();
      if (!mounted) return;
      setState(() => _detail = detail);
      unawaited(_completeInfo());
      final wanted = _selectedSeason;
      if (_isSeries) {
        final season =
            detail.seasons.where((one) => one.url == wanted?.url).firstOrNull ??
            detail.seasons.firstOrNull;
        if (season != null) await _loadSeason(season, quiet: true);
      } else {
        await _refreshProgress();
      }
    } catch (error) {
      if (mounted) _snack(errorText(error));
    }
  }

  Future<void> _load() async {
    _opening
      ..reset()
      ..start();
    setState(() {
      _loading = true;
      _error = null;
    });
    if (!_languageChecked) {
      _languageChecked = true;
      final wanted = contentLanguage.value;
      final current = _languageOf(_source);
      if (current.isNotEmpty && current != wanted) {
        final found = await _useLanguage(wanted);
        if (!mounted) return;
        if (!found) _snack(_notFoundMessage(wanted));
      }
    }
    // The page as it was the last time, while the source answers.
    MediaDetail? known;
    Future<void>? opening;
    if (_detail == null && widget.kind != 'live') {
      try {
        known = await knownPage(source: _source, url: _url);
      } catch (_) {
        // The source will answer.
      }
      if (!mounted) return;
      if (known != null) {
        setState(() {
          _detail = known;
          _loading = false;
        });
        opening = _openCurrentSeason();
      }
    }
    try {
      MediaDetail detail;
      try {
        detail = await _openPage();
      } catch (error) {
        // What is already on screen is good enough, and a slow connection
        // will not be faster elsewhere.
        if (known != null || error is TimeoutException || !mounted) rethrow;
        final other = await _otherVersion();
        if (other == null) rethrow;
        detail = other;
      }
      if (!mounted) return;
      var following = false;
      try {
        following = await isFollowed(
          provider: _source,
          seriesTitle: detail.title,
        ).timeout(const Duration(seconds: 5));
      } catch (_) {
        // The follow button is optional.
        following = false;
      }
      if (!mounted) return;
      setState(() {
        _detail = detail;
        _following = following;
        _loading = false;
      });
      final info = _completeInfo();
      if (_isSeries) {
        await opening;
        // A new season came out since: choose again.
        if (known == null || !listEquals(known.seasons, detail.seasons)) {
          // The one on screen may have moved or failed to load.
          if (!detail.seasons.contains(_selectedSeason) ||
              _seasonError != null) {
            _selectedSeason = null;
          }
          await _openCurrentSeason();
        }
      } else {
        await _refreshProgress();
      }
      unawaited(
        info.then((_) {
          if (mounted) return _findSimilar();
        }),
      );
      await _playAtOnce();
    } catch (error) {
      if (!mounted) return;
      // What is on screen is better than an error.
      if (known != null) {
        await opening;
        await _playAtOnce();
        return;
      }
      setState(() {
        _loading = false;
        _error = errorText(error);
      });
    }
  }

  /// The page was opened by a play button.
  Future<void> _playAtOnce() async {
    if (!mounted || !widget.autoplay || _autoplayed) return;
    _autoplayed = true;
    await _playMain();
  }

  /// The rating, the cast... come from another site: the page is shown before.
  Future<void> _completeInfo() async {
    final (source, url) = (_source, _url);
    if (_kind == 'live') return;
    try {
      final info = await completeInfo(
        source: source,
        url: url,
      ).timeout(const Duration(seconds: 25));
      final detail = _detail;
      if (!mounted || detail == null || source != _source || url != _url) {
        return;
      }
      setState(
        () => _detail = MediaDetail(
          source: detail.source,
          title: detail.title,
          url: detail.url,
          image: detail.image,
          kind: detail.kind,
          info: info,
          players: detail.players,
          seasons: detail.seasons,
        ),
      );
    } catch (_) {
      // The page is good enough without.
    }
  }

  Future<void> _findSimilar() async {
    final detail = _detail;
    if (detail == null || detail.kind == 'live' || savingData) return;
    if (detail.info.genres.isEmpty || _similar.isNotEmpty) return;
    try {
      final found = await similarTitles(
        title: _title,
        genres: detail.info.genres,
        isMovie: !_isSeries,
      ).timeout(const Duration(seconds: 25));
      if (mounted) setState(() => _similar = found);
    } catch (_) {
      // The page is complete without.
    }
  }

  static String _languageOf(String source) {
    try {
      return sourceLanguage(source: source);
    } catch (_) {
      return '';
    }
  }

  String _notFoundMessage(String wanted) => wanted == 'en'
      ? tr('Introuvable en anglais : voici la version française.')
      : tr('Introuvable en français : voici la version anglaise.');

  /// Point the page to the same title on a source of [language].
  Future<bool> _useLanguage(String language) async {
    final title = _title;
    _wantedSeason = _seasonNumber(_selectedSeason?.title ?? title);
    setState(() {
      _loadingMessage = language == 'en'
          ? tr('Recherche de la version anglaise…')
          : tr('Recherche de la version française…');
    });
    try {
      final card = await findInLanguage(
        card: MediaCard(
          source: _source,
          // Some sources have a page per season.
          title: (_wantedSeason ?? 1) > 1 && _seasonNumber(title) == null
              ? '$title - Saison $_wantedSeason'
              : title,
          url: _url,
          image: _image,
          kind: _kind,
          subtitle: '',
        ),
        language: language,
      ).timeout(_upTo(30));
      if (card == null) return false;
      _source = card.source;
      _url = card.url;
      return true;
    } catch (_) {
      return false;
    } finally {
      _loadingMessage = '';
      if (mounted) setState(() {});
    }
  }

  /// A recent film often exists in one language only, or its page is gone in
  /// the other. The version that can be played is opened, and said.
  Future<MediaDetail?> _otherVersion() async {
    final language = _languageOf(_source);
    if (language.isEmpty) return null;
    final (source, url) = (_source, _url);
    if (url != widget.url) {
      // The page that was clicked is the other version.
      _source = widget.source;
      _url = widget.url;
    } else if (!await _useLanguage(_otherLanguage)) {
      return null;
    }
    try {
      final other = await _openPage();
      if (mounted) _snack(_notFoundMessage(language));
      return other;
    } catch (_) {
      // Back to the first page, and to its own error.
      _source = source;
      _url = url;
      return null;
    }
  }

  String get _otherLanguage => switch (_languageOf(_source)) {
    '' => '',
    'en' => 'fr',
    _ => 'en',
  };

  void _offerOtherLanguage(String message) {
    final other = _otherLanguage;
    if (other.isEmpty) return _snack(message);
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(
          content: Text(message),
          duration: const Duration(seconds: 8),
          action: SnackBarAction(
            label: other == 'en'
                ? tr('Regarder en anglais')
                : tr('Regarder en français'),
            onPressed: () {
              if (mounted && !_busy) _switchLanguage();
            },
          ),
        ),
      );
  }

  /// Button "Regarder en anglais" / "Regarder en français".
  Future<void> _switchLanguage() async {
    final wanted = _otherLanguage;
    _opening
      ..reset()
      ..start();
    setState(() => _busy = true);
    final found = await _useLanguage(wanted);
    if (!mounted) return;
    if (!found) {
      setState(() => _busy = false);
      _snack(_notFoundMessage(wanted));
      return;
    }
    setState(() {
      _busy = false;
      _detail = null;
      _selectedSeason = null;
      _season = null;
      _lastWatched = null;
      _progress = const {};
      _filmWatched = false;
      _similar = const [];
      _languageIndex = 0;
      _playerLanguage = null;
      _showPlayerList = false;
    });
    await _load();
  }

  static int? _seasonNumber(String title) => seasonIn(title);

  String get _title {
    final detailTitle = _detail?.title ?? '';
    return detailTitle.isNotEmpty ? detailTitle : widget.title;
  }

  String get _kind => _detail?.kind ?? widget.kind;

  String get _image {
    // The poster of the card is already on screen: do not load another one.
    if (widget.image.isNotEmpty) return widget.image;
    if (_match.homeLogo.isNotEmpty) return _match.homeLogo;
    return _detail?.image ?? '';
  }

  bool get _isSeries {
    final detail = _detail;
    return detail != null &&
        (detail.kind == 'series' ||
            detail.kind == 'anime' ||
            detail.seasons.isNotEmpty);
  }

  /// Open the season being watched, or the first one: no extra click.
  Future<void> _openCurrentSeason() async {
    final seasons = _detail?.seasons ?? const <SeasonRef>[];
    if (seasons.isEmpty) return;
    await _refreshLastWatched();
    if (!mounted || _selectedSeason != null) return;
    final last = _lastWatched;
    await _loadSeason(
      seasons.firstWhere(
        (season) =>
            last != null &&
            (season.title == last.seasonTitle ||
                (last.seasonUrl.isNotEmpty && season.url == last.seasonUrl)),
        // A card may point to a given season ("Tracker - Saison 4").
        orElse: () => seasons.firstWhere(
          (season) => _pageId(season.url) == _pageId(_url),
          orElse: () => seasons.firstWhere(
            (season) =>
                _wantedSeason != null &&
                _seasonNumber(season.title) == _wantedSeason,
            orElse: () => seasons.first,
          ),
        ),
      ),
    );
  }

  static String _pageId(String url) {
    final page = url.split('/').where((part) => part.isNotEmpty).lastOrNull;
    return RegExp(r'^\d+').stringMatch(page ?? '') ?? url;
  }

  /// "Tracker - Saison 4" is one season of "Tracker". The full title is kept
  /// as the key of the history shared with the terminal.
  String get _displayTitle {
    if (_kind == 'live' &&
        _match.homeTeam.isNotEmpty &&
        _match.awayTeam.isNotEmpty) {
      return '${_match.homeTeam} - ${_match.awayTeam}';
    }
    return (_detail?.seasons.length ?? 0) > 1
        ? _title.replaceFirst(
            RegExp(
              r'\s*[-–:]\s*(?:Saison|Season)\s+\d+\s*$',
              caseSensitive: false,
            ),
            '',
          )
        : _title;
  }

  Future<void> _refreshLastWatched() async {
    try {
      final history = await continueWatching(limit: 200)
          .timeout(const Duration(seconds: 5));
      if (!mounted) return;
      HistoryEntry? found;
      for (final entry in history) {
        if (entry.source == _source && entry.seriesTitle == _title) {
          found = entry;
          break;
        }
      }
      setState(() => _lastWatched = found);
    } catch (_) {
      // Without history, playback starts from the first episode.
    }
  }

  Future<void> _refreshProgress() async {
    await _readProgress();
    if (!mounted) return;
    unawaited(_linkKnown());
    _lookAhead();
  }

  Future<void> _readProgress() async {
    await _refreshLastWatched();
    if (_detail != null && !_isSeries && _kind != 'live') {
      try {
        final points = await seasonProgress(
          seriesTitle: _title,
          seasonTitle: 'Movie',
          episodeTitles: [_title],
        ).timeout(const Duration(seconds: 5));
        if (mounted) setState(() => _filmWatched = points.first.watched);
      } catch (_) {
        // Only a mark.
      }
      return;
    }
    final season = _season;
    if (season == null || season.groups.isEmpty) return;
    final titles = {
      for (final group in season.groups)
        for (final episode in group.episodes) episode.title,
    }.toList();
    try {
      final points = await seasonProgress(
        seriesTitle: _title,
        seasonTitle: season.title,
        episodeTitles: titles,
      ).timeout(const Duration(seconds: 5));
      if (!mounted || !identical(season, _season)) return;
      setState(() => _progress = Map.fromIterables(titles, points));
      _keepFinished(season);
    } catch (_) {
      // Progress marks are optional.
    }
  }

  List<EpisodeOption> get _episodes {
    final groups = _season?.groups ?? const <LanguageEpisodes>[];
    if (groups.isEmpty) return const [];
    return groups[_languageIndex.clamp(0, groups.length - 1)].episodes;
  }

  /// The episode the main button plays: the one in progress, else the one
  /// following the last watched, else the first.
  EpisodeOption? get _currentEpisode {
    final episodes = _episodes;
    if (episodes.isEmpty) return null;
    final last = _lastWatched;
    if (last == null || last.seasonTitle != _season?.title) {
      return episodes.first;
    }
    final index = episodes.indexWhere(
      (episode) => episode.title == last.episodeTitle,
    );
    if (index < 0) return episodes.first;
    final finished = _progress[last.episodeTitle]?.watched ?? last.watched;
    return finished && index + 1 < episodes.length
        ? episodes[index + 1]
        : episodes[index];
  }

  Future<void> _mark(
    List<String> episodes, {
    required bool watched,
    bool undone = false,
  }) async {
    final season = _isSeries ? _season?.title : 'Movie';
    if (season == null) return;
    // Those already so stay so when it is undone.
    final changed = [
      for (final one in episodes)
        if ((_isSeries ? _progress[one]?.watched ?? false : _filmWatched) !=
            watched)
          one,
    ];
    try {
      await setWatched(
        seriesTitle: _title,
        seasonTitle: season,
        episodeTitles: episodes,
        watched: watched,
      ).timeout(const Duration(seconds: 8));
      await _refreshProgress();
      unawaited(shelf.load());
      if (!mounted || undone || changed.isEmpty) return;
      showUndo(
        context,
        watched ? tr('Marqué comme vu.') : tr('Marqué comme non vu.'),
        () {
          if (mounted) _mark(changed, watched: !watched, undone: true);
        },
      );
    } catch (error) {
      if (mounted) _snack(errorText(error));
    }
  }

  /// The season to begin once this one is finished.
  SeasonRef? get _seasonToStart {
    final last = _lastWatched;
    final season = _season;
    final episodes = _episodes;
    if (last == null || season == null || episodes.isEmpty) return null;
    if (last.seasonTitle != season.title ||
        episodes.last.title != last.episodeTitle ||
        !(_progress[last.episodeTitle]?.watched ?? last.watched)) {
      return null;
    }
    return seasonAfter(
      _detail?.seasons ?? const [],
      season.title,
      _selectedSeason?.url ?? '',
    );
  }

  Future<void> _loadSeason(SeasonRef season, {bool quiet = false}) async {
    if (quiet) {
      final shown = _selectedSeason;
      try {
        final loaded = await openSeason(
          source: _source,
          url: season.url,
        ).timeout(const Duration(seconds: 40));
        // Another season was chosen meanwhile: it stays.
        if (!mounted || !identical(shown, _selectedSeason)) return;
        setState(() {
          _selectedSeason = season;
          _season = loaded;
          _seasonError = null;
          _seasonLoading = false;
        });
        await _refreshProgress();
      } catch (error) {
        if (mounted) _snack(errorText(error));
      }
      return;
    }
    _episodeSearch.clear();
    setState(() {
      _selectedSeason = season;
      _sliceShown = null;
      _season = null;
      _progress = const {};
      _seasonError = null;
      _seasonLoading = true;
      _languageIndex = 0;
    });
    bool left() => !mounted || !identical(_selectedSeason, season);
    void showSeason(SeasonDetail loaded, String? preferred) => setState(() {
      // The version on screen, else VF or VOSTFR, sub or dub as the last time.
      final shown = _season?.groups.elementAtOrNull(_languageIndex)?.language;
      final last = SeriesMemory.get(_source, _title, 'language');
      _season = loaded;
      _seasonLoading = false;
      _languageIndex = [shown, last, preferred]
          .map((name) => loaded.groups.indexWhere((g) => g.language == name))
          .firstWhere((index) => index >= 0, orElse: () => 0);
    });
    final answer = openSeason(
      source: _source,
      url: season.url,
    ).timeout(const Duration(seconds: 50));
    // Its failure is read below, after the episodes of the last time.
    answer.ignore();
    final preferred = await _preferredVersion();
    try {
      final known = await knownSeason(source: _source, url: season.url);
      if (left()) return;
      if (known != null) {
        showSeason(known, preferred);
        unawaited(_readProgress());
      }
    } catch (_) {
      // The source will answer.
    }
    try {
      final loaded = await answer;
      if (left()) return;
      showSeason(loaded, preferred);
      unawaited(_refreshProgress());
    } catch (error) {
      if (left()) return;
      // The episodes on screen are better than an error.
      if (_season != null) {
        unawaited(_refreshProgress());
        return;
      }
      setState(() {
        _seasonLoading = false;
        _seasonError = errorText(error);
      });
    }
  }

  String get _versionKey => 'freeflix.version.${_languageOf(_source)}';

  Future<String?> _preferredVersion() async {
    try {
      return (await SharedPreferences.getInstance()).getString(_versionKey);
    } catch (_) {
      return null;
    }
  }

  void _pickVersion(int index, String language) {
    setState(() => _languageIndex = index);
    unawaited(SeriesMemory.set(_source, _title, 'language', language));
    unawaited(() async {
      try {
        await (await SharedPreferences.getInstance()).setString(
          _versionKey,
          language,
        );
      } catch (_) {
        // Only a convenience.
      }
    }());
  }

  /// Films and seasons are heavy: a phone away from the Wi-Fi asks first.
  Future<bool> _acceptMobileData() async {
    if (!meteredNetwork.value || prefs.wifiOnly) return true;
    final answer = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        backgroundColor: Look.surface,
        title: Text(tr('Télécharger sans Wi-Fi ?')),
        content: Text(
          tr('Tu es en données mobiles : ce téléchargement peut coûter cher.'),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(tr('Annuler')),
          ),
          FilledButton(
            autofocus: true,
            onPressed: () => Navigator.pop(context, true),
            child: Text(tr('Télécharger')),
          ),
        ],
      ),
    );
    return answer ?? false;
  }

  Future<void> _downloadWholeSeason() async {
    final season = _season;
    final episodes = _episodes;
    if (season == null || episodes.isEmpty || _busy) return;
    final settings = await appSettings()
        .timeout(const Duration(seconds: 5))
        .then<AppSettings?>((value) => value)
        .catchError((_) => null);
    if (!mounted) return;
    var height = int.tryParse(settings?.downloadQuality ?? '') ?? 0;
    final free = downloadSpaceLeft();
    double needed() =>
        estimatedSize(height: height == 0 ? 1080 : height, minutes: _minutes) *
        episodes.length;
    // Zero: the disk did not say.
    bool tooBig() => free > 0 && needed() > free;
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) => StatefulBuilder(
        builder: (dialogContext, update) => AlertDialog(
          backgroundColor: Look.surface,
          title: Text(tr('Télécharger {0} épisodes ?', [episodes.length])),
          content: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (final choice in const [0, 2160, 1080, 720, 480, 360])
                    ChoiceChip(
                      label: Text(
                        choice == 0 ? tr('La meilleure') : '${choice}p',
                      ),
                      selected: height == choice,
                      onSelected: (_) => update(() => height = choice),
                    ),
                ],
              ),
              const SizedBox(height: 16),
              Text(
                tr('Environ {0} en tout, {1} libres.', [
                  sizeLabel(needed()),
                  sizeLabel(free),
                ]),
                style: tooBig()
                    ? const TextStyle(color: AppColors.warning)
                    : null,
              ),
              if (tooBig()) ...[
                const SizedBox(height: 6),
                Text(
                  tr(
                    'Il n’y a sûrement pas assez de place : choisis une qualité plus légère ou libère le disque.',
                  ),
                  style: const TextStyle(color: AppColors.warning),
                ),
              ],
              const SizedBox(height: 10),
              Text(
                tr(
                  'Si un épisode n’a pas cette qualité, la plus proche est prise. Les épisodes déjà présents sont ignorés.',
                ),
                style: const TextStyle(color: AppColors.muted),
              ),
            ],
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(dialogContext, false),
              child: Text(tr('Annuler')),
            ),
            FilledButton(
              autofocus: true,
              onPressed: () => Navigator.pop(dialogContext, true),
              child: Text(
                tooBig() ? tr('Télécharger quand même') : tr('Télécharger'),
              ),
            ),
          ],
        ),
      ),
    );
    if (confirmed != true || !mounted) return;
    if (!await _acceptMobileData()) return;
    if (!await ensureDownloadAccess()) {
      if (mounted) {
        _snack(
          tr('Autorise l’accès au stockage pour enregistrer dans Download.'),
        );
      }
      return;
    }
    final before = {for (final job in _jobs) job.id};
    final pages = {
      for (final episode in episodes)
        _episodeName(season.title, episode.title): _episodePage(episode),
    };
    try {
      final added = await downloadSeason(
        source: _source,
        episodes: [
          for (final episode in episodes)
            EpisodeOption(
              title: _episodeName(season.title, episode.title).title,
              url: episode.url,
              players: episode.players,
            ),
        ],
        subfolder: _episodeName(season.title, '').folder,
        height: height,
        image: _image,
      );
      // Even if the page was left meanwhile.
      final jobs = await downloadJobs();
      final fresh = DownloadIndex([
        for (final job in jobs)
          if (!before.contains(job.id)) job,
      ]);
      await LocalPages.link({
        for (final MapEntry(key: name, value: page) in pages.entries)
          if (fresh.of(page, name) case final job?) job.id: page,
      });
      if (!mounted) return;
      _jobs = const [];
      unawaited(_readJobs());
      ScaffoldMessenger.of(context)
        ..hideCurrentSnackBar()
        ..showSnackBar(
          SnackBar(
            content: Text(
              added == 0
                  ? tr('Toute la saison est déjà dans les téléchargements.')
                  : trCount(
                      added,
                      '{0} épisode ajouté aux téléchargements',
                      '{0} épisodes ajoutés aux téléchargements',
                    ),
            ),
            action: SnackBarAction(
              label: tr('Voir'),
              onPressed: () => appRouter.go('/downloads'),
            ),
          ),
        );
    } catch (error) {
      if (mounted) {
        _snack(tr('Téléchargement impossible : {0}', [errorText(error)]));
      }
    }
  }

  Future<void> _toggleFollowing() async {
    if (_kind == 'live') return;
    final next = !_following;
    setState(() => _following = next);
    try {
      await setFollowed(
        provider: _source,
        seriesTitle: _title,
        seriesUrl: _url,
        seasonUrl: _selectedSeason?.url ?? _season?.url ?? _url,
        image: _image,
        kind: _kind == 'movie' ? 'movie' : '',
        followed: next,
      ).timeout(const Duration(seconds: 10));
      if (mounted) {
        unawaited(shelf.load());
        if (next) {
          _snack(
            _isSeries
                ? tr('Série suivie : tu seras prévenu des nouvelles sorties.')
                : tr('Ajouté à ta liste.'),
          );
        } else {
          showUndo(context, tr('Retiré de ta liste.'), () {
            if (mounted && !_following) unawaited(_toggleFollowing());
          });
        }
        if (next && _isSeries) {
          // Remembers what exists today: only what follows is new.
          unawaited(allowNotifications());
          unawaited(checkForReleases());
        }
      }
    } catch (error) {
      if (!mounted) return;
      setState(() => _following = !next);
      _snack(
        tr('Impossible de mettre à jour le suivi : {0}', [errorText(error)]),
      );
    }
  }

  Timer? _lookAheadTimer;

  /// Look for the link of the main button while the page is being read. Only
  /// for who stays on it: passing by must not cost the sources anything.
  void _lookAhead() {
    _lookAheadTimer?.cancel();
    _lookAheadTimer = Timer(const Duration(milliseconds: 900), () async {
      try {
        await _prepareLink();
      } catch (_) {
        // Only a head start.
      }
    });
  }

  bool get _isBeingRead =>
      mounted &&
      !_busy &&
      !savingData &&
      !watching.value &&
      (ModalRoute.of(context)?.isCurrent ?? false);

  Future<void> _prepareLink() async {
    final detail = _detail;
    if (detail == null || detail.kind == 'live' || _kind == 'live') return;
    if (!_isBeingRead) return;
    final source = _source;
    var players = const <PlayOption>[];
    var place = 0.0;
    if (_isSeries) {
      final episode = _currentEpisode;
      if (episode == null || _seasonToStart != null) return;
      if (_jobOf(episode)?.status == 'completed') return;
      final known = _progress[episode.title];
      if (known != null && !known.watched) place = known.position;
      players = episode.players.isEmpty
          ? await LinkAhead.players(source, episode.url)
          : episode.players;
    } else {
      if (_jobOf(null)?.status == 'completed') return;
      final last = _lastWatched;
      if (last != null && !last.watched) place = last.position;
      players = _moviePlayers(detail);
    }
    if (players.isEmpty) return;
    await StartQuality.load();
    final store = await SharedPreferences.getInstance();
    if (!_isBeingRead || source != _source) return;
    final first = PlayerMemory.sort(source, detail.title, players).first;
    final chosen = store.getInt('freeflix.play.height') ?? 0;
    LinkAhead.prepare(
      source,
      first,
      chosen == 0 ? StartQuality.of(source, first.name, 1080) : chosen,
      rate: chosen == 0 ? StartQuality.rate() : 0,
      // As the player does: a few seconds before, to find the thread again.
      start: place > 30 ? place - 5 : 0,
    ).ignore();
  }

  /// Main button: resume or start the film or the current episode.
  Future<void> _playMain() async {
    final detail = _detail;
    if (detail == null || _busy) return;
    if (_kind == 'live') return _pickQuality(detail);
    if (_isSeries) {
      final next = _seasonToStart;
      if (next != null) {
        await _loadSeason(next);
        if (!mounted || _season == null) return;
      }
      final episode = _currentEpisode;
      if (episode != null) await _openEpisode(episode);
      return;
    }
    if (await _playFile(_jobOf(null), _filmPage) || !mounted) return;
    final players = _moviePlayers(detail);
    if (players.isEmpty) {
      _snack(tr('Aucun lecteur disponible pour ce titre.'));
      return;
    }
    _playAny(players, _displayTitle, metadata: _movieMetadata(detail));
  }

  Future<void> _openEpisode(
    EpisodeOption episode, {
    _EpisodeAction action = _EpisodeAction.play,
  }) async {
    if (action == _EpisodeAction.play &&
        await _playFile(_jobOf(episode), _episodePage(episode))) {
      return;
    }
    if (!mounted) return;
    var players = episode.players;
    if (players.isEmpty) {
      setState(() => _busy = true);
      try {
        players = await LinkAhead.players(_source, episode.url);
      } catch (error) {
        if (mounted) {
          _offerOtherLanguage(
            tr('Lecteurs indisponibles : {0}', [errorText(error)]),
          );
        }
        if (mounted) setState(() => _busy = false);
        return;
      }
      if (mounted) setState(() => _busy = false);
    }
    if (!mounted) return;
    if (players.isEmpty) {
      _offerOtherLanguage(tr('Aucun lecteur disponible pour cet épisode.'));
      return;
    }
    final seasonTitle = _seasonTitle;
    final playlist = _seasonPlaylist();
    if (action == _EpisodeAction.download) {
      await _downloadAny(
        players,
        _episodeName(seasonTitle, episode.title),
        _episodePage(episode),
      );
      return;
    }
    final metadata = PlaybackMetadata(
      seriesTitle: _detail?.title ?? widget.title,
      seasonTitle: seasonTitle,
      episodeTitle: episode.title,
      seriesUrl: _url,
      seasonUrl: _selectedSeason?.url ?? _url,
      episodeUrl: episode.url,
      image: _image,
      genres: _detail?.info.genres ?? const [],
      playlist: playlist,
    );
    if (action == _EpisodeAction.play) {
      _playAny(players, episode.title, metadata: metadata);
    } else {
      _showPlayers(
        episode.title,
        players,
        download: _episodeName(seasonTitle, episode.title),
        page: _episodePage(episode),
        metadata: metadata,
      );
    }
  }

  DownloadName _episodeName(String seasonTitle, String episode) {
    final groups = _season?.groups ?? const [];
    return DownloadName.episode(
      series: _title,
      season: seasonTitle,
      episode: episode,
      version: groups.length < 2
          ? ''
          : groups[_languageIndex.clamp(0, groups.length - 1)].language,
    );
  }

  DownloadName get _filmName =>
      DownloadName.film(_title, year: _detail?.info.year ?? '');

  /// Episodes of the season/language currently displayed, used by the
  /// player's playlist button to jump between episodes.
  List<PlaylistEntry> _seasonPlaylist() {
    final groups = _season?.groups;
    if (groups == null || groups.isEmpty) return const [];
    final index = _languageIndex.clamp(0, groups.length - 1);
    final group = groups[index];
    return [
      for (final episode in group.episodes)
        PlaylistEntry(
          title: episode.title,
          url: episode.url,
          players: episode.players,
        ),
    ];
  }

  void _playAny(
    List<PlayOption> players,
    String title, {
    PlaybackMetadata metadata = emptyPlaybackMetadata,
  }) {
    _startPlayback(players, title, 0, metadata: metadata);
  }

  Future<void> _startPlayback(
    List<PlayOption> players,
    String title,
    int startIndex, {
    PlaybackMetadata metadata = emptyPlaybackMetadata,
  }) async {
    if (players.isEmpty) return;
    // The streams of a channel are left as they are.
    final alive = _kind == 'live'
        ? players
        : LivePlayers.worthTrying(_source, players);
    final id = PlaybackSessionStore.create(
      source: _source,
      title: title,
      players: alive,
      startIndex: identical(alive, players)
          ? startIndex
          : math.max(0, alive.indexOf(players[startIndex])),
      metadata: metadata,
    );
    final other = _otherLanguage;
    final wanted = await context.push<String>(
      Uri(
        path: '/player',
        queryParameters: {'session': id, if (other.isNotEmpty) 'other': other},
      ).toString(),
    );
    if (!mounted) return;
    if (wanted != null && wanted.isNotEmpty && !_busy) {
      final before = _url;
      await _switchLanguage();
      // An episode is picked again: the two versions may be cut differently.
      if (mounted && _url != before && !_isSeries) await _playMain();
      return;
    }
    await _refreshProgress();
  }

  void _snack(String message) {
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(message)));
  }

  Future<void> _downloadAny(
    List<PlayOption> players,
    DownloadName name,
    LocalPage page,
  ) async {
    final DownloadName(:title, folder: subfolder) = name;
    if (_busy || players.isEmpty) return;
    if (!await _acceptMobileData()) return;
    if (!await ensureDownloadAccess()) {
      if (mounted) {
        _snack(
          tr('Autorise l’accès au stockage pour enregistrer dans Download.'),
        );
      }
      return;
    }
    if (!mounted) return;
    var usual = 0;
    try {
      final settings = await appSettings().timeout(const Duration(seconds: 5));
      usual = int.tryParse(settings.downloadQuality) ?? 0;
    } catch (_) {
      // Then none is put forward.
    }
    if (!mounted) return;
    _showDownloadQuality(players, title, subfolder, usual, page);
  }

  Future<List<PlayOption>> _playersElsewhere(
    String title,
    String subfolder,
    String language,
  ) {
    final slash = subfolder.indexOf('/');
    return sameEpisodeElsewhere(
      source: _source,
      series: slash < 0 ? _title : subfolder.substring(0, slash),
      season: slash < 0 ? 'Movie' : subfolder.substring(slash + 1),
      episode: slash < 0
          ? ''
          : title.replaceFirst(RegExp(r'^.*? - S\d+E'), 'Episode '),
      language: language,
    );
  }

  double get _minutes {
    final known = minutesIn(_detail?.info.runtime ?? '');
    if (known > 0) return known;
    return _kind == 'anime' ? 24 : (_isSeries ? 45 : 110);
  }

  void _showDownloadQuality(
    List<PlayOption> players,
    String title,
    String subfolder,
    int usual,
    LocalPage page,
  ) {
    final choices = DownloadChoices(
      _source,
      players,
      elsewhere: () =>
          _playersElsewhere(title, subfolder, players.first.language),
    );
    showModalBottomSheet<void>(
      context: context,
      backgroundColor: Look.surface,
      showDragHandle: true,
      isScrollControlled: true,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(26)),
      ),
      builder: (sheetContext) => DownloadSheet(
        title: title,
        choices: choices,
        usual: usual,
        space: downloadSpaceLeft(),
        bytesOf: (choice) => estimatedSize(
          height: choice.height,
          minutes: _minutes,
          bandwidth: choice.variant?.bandwidth.toDouble() ?? 0,
        ),
        onPick: (choice) {
          final candidates = choices.candidates(choice);
          Navigator.pop(sheetContext);
          final variant = choice.variant;
          _startDownload(
            choice.stream,
            candidates,
            title,
            subfolder,
            page: page,
            height: variant?.height ?? 0,
            quality:
                variant?.label ??
                (choice.height == 0 ? 'Auto' : '${choice.height}p'),
            // A variant without a height can only be designated by its link.
            url: variant != null && variant.height == 0 ? variant.url : null,
          );
        },
      ),
    );
  }

  Future<void> _startDownload(
    StreamResult? stream,
    List<PlayOption> players,
    String title,
    String subfolder, {
    required LocalPage page,
    required int height,
    required String quality,
    String? url,
  }) async {
    try {
      final id = await startDownload(
        source: _source,
        players: players,
        height: height,
        url: url ?? stream?.url ?? '',
        headers: stream?.headers ?? const [],
        title: title,
        subfolder: subfolder,
        image: _image,
        quality: quality,
      );
      await LocalPages.link({id: page});
      if (!mounted) return;
      _jobs = const [];
      unawaited(_readJobs());
      _snack(tr('Ajouté aux téléchargements : {0}', [title]));
    } catch (error) {
      if (mounted) {
        _snack(tr('Téléchargement impossible : {0}', [errorText(error)]));
      }
    }
  }

  Future<void> _share() async {
    final year = cleanFact(_detail?.info.year ?? '');
    final said = await shareText(
      tr('Je te conseille « {0} » sur FreeFlix CLI App.', [
        year.isEmpty ? _displayTitle : '$_displayTitle ($year)',
      ]),
    );
    if (said.isNotEmpty && mounted) _snack(said);
  }

  Future<void> _openTrailer(String trailer) async {
    // Some pages only give the number of the video.
    final address = trailer.startsWith('http')
        ? trailer
        : 'https://www.youtube.com/watch?v=$trailer';
    if (await openInBrowser(address) || !mounted) return;
    _snack(await shareText(address));
  }

  void _showPlayers(
    String title,
    List<PlayOption> players, {
    DownloadName? download,
    LocalPage? page,
    PlaybackMetadata metadata = emptyPlaybackMetadata,
  }) {
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: Look.surface,
      showDragHandle: true,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(26)),
      ),
      builder: (sheetContext) {
        return SafeArea(
          child: Padding(
            padding: const EdgeInsets.fromLTRB(24, 4, 24, 28),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  trName(title),
                  style: Theme.of(context).textTheme.titleLarge,
                ),
                const SizedBox(height: 6),
                Text(
                  tr('Choisis un lecteur'),
                  style: Theme.of(context).textTheme.bodyMedium
                      ?.copyWith(color: AppColors.muted),
                ),
                const SizedBox(height: 16),
                if (players.isEmpty)
                  Text(tr('Aucun lecteur disponible pour cet épisode.'))
                else ...[
                  Wrap(
                    spacing: 10,
                    runSpacing: 10,
                    children: [
                      FilledButton.icon(
                        onPressed: () {
                          Navigator.pop(sheetContext);
                          _playAny(players, title, metadata: metadata);
                        },
                        icon: const Icon(Icons.play_arrow_rounded, size: 20),
                        label: Text(tr('Lancer la lecture')),
                      ),
                      OutlinedButton.icon(
                        onPressed: () {
                          Navigator.pop(sheetContext);
                          _downloadAny(
                            players,
                            download ?? _filmName,
                            page ?? _filmPage,
                          );
                        },
                        icon: const Icon(Icons.download_rounded, size: 18),
                        label: Text(tr('Télécharger')),
                      ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  Text(
                    tr('Ou choisis un lecteur précis :'),
                    style: Theme.of(context).textTheme.bodyMedium
                        ?.copyWith(color: AppColors.muted),
                  ),
                  const SizedBox(height: 10),
                  Flexible(
                    child: SingleChildScrollView(
                      child: LivePlayerList(
                        source: _source,
                        players: players,
                        onPick: (player) {
                          Navigator.pop(sheetContext);
                          _startPlayback(
                            players,
                            title,
                            players.indexOf(player),
                            metadata: metadata,
                          );
                        },
                      ),
                    ),
                  ),
                ],
              ],
            ),
          ),
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final detail = _detail;
    return Scaffold(
      backgroundColor: Look.bg,
      extendBodyBehindAppBar: true,
      appBar: AppBar(
        backgroundColor: Colors.transparent,
        title: ValueListenableBuilder(
          valueListenable: _titleGone,
          builder: (context, gone, _) => AnimatedSwitcher(
            duration: const Duration(milliseconds: 180),
            child: gone && !_isMatch
                ? Text(
                    _displayTitle,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  )
                : const SizedBox.shrink(),
          ),
        ),
        leading: IconButton(
          tooltip: tr('Retour'),
          onPressed: () {
            if (context.canPop()) {
              context.pop();
            } else {
              context.go('/');
            }
          },
          icon: const Icon(Icons.arrow_back_rounded),
        ),
        actions: [
          if (_detail != null && _kind != 'live')
            IconButton(
              tooltip: tr('Partager'),
              onPressed: _share,
              icon: const Icon(Icons.share_outlined),
            ),
          if (_detail != null && _kind != 'live')
            IconButton(
              tooltip: _following
                  ? tr('Retirer de ma liste')
                  : tr('Ajouter à ma liste'),
              onPressed: _toggleFollowing,
              icon: PopSwitch(
                on: _following,
                child: Icon(
                  _following
                      ? Icons.bookmark_rounded
                      : Icons.bookmark_add_outlined,
                  color: _following ? Look.accent : null,
                ),
              ),
            ),
        ],
      ),
      body: _LitPage(
        image: _image,
        opposite: _isMatch ? _match.awayLogo : '',
        child: _loading
            // Title and poster are already known: show them right away.
            ? Padding(
                padding: pagePadding(context, top: 24),
                child: Align(
                  alignment: Alignment.topCenter,
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(
                      minWidth: double.infinity,
                    ),
                    child: SingleChildScrollView(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          if (_isMatch)
                            MatchHeader(match: _match, busy: true)
                          else ...[
                            _DetailHeader(
                              title: _displayTitle,
                              image: _image,
                              source: _source,
                              kind: _kind,
                              flight: _flight,
                            ),
                            const SizedBox(height: 24),
                            LinearProgressIndicator(
                              color: Look.accent,
                              backgroundColor: Look.surfaceAlt,
                            ),
                            if (_kind == 'series' || _kind == 'anime') ...[
                              const SizedBox(height: 30),
                              const _GhostEpisodes(),
                            ],
                          ],
                          if (_loadingMessage.isNotEmpty) ...[
                            const SizedBox(height: 12),
                            Text(_loadingMessage),
                          ],
                        ],
                      ),
                    ),
                  ),
                ),
              )
            : _error != null && _isMatch
            ? SingleChildScrollView(
                padding: pagePadding(context, top: 24),
                child: MatchHeader(
                  match: _match,
                  actions: _withBell(
                    MatchNotice(match: _match, onRetry: _load),
                  ),
                ),
              )
            : _error != null
            ? Container(
                padding: const EdgeInsets.all(32),
                alignment: Alignment.topCenter,
                child: EmptyState(
                  icon: _kind == 'live'
                      ? Icons.sports_soccer_rounded
                      : Icons.cloud_off_rounded,
                  title: _kind == 'live'
                      ? tr('Ce match n’est pas encore diffusé')
                      : tr('Fiche indisponible'),
                  message: _kind == 'live'
                      ? tr('Réessaie dans quelques minutes.')
                      : _error!,
                  action: Wrap(
                    spacing: 10,
                    runSpacing: 10,
                    alignment: WrapAlignment.center,
                    children: [
                      FilledButton.icon(
                        onPressed: () {
                          _searchedAgain = false;
                          _load();
                        },
                        icon: const Icon(Icons.refresh_rounded, size: 18),
                        label: Text(tr('Réessayer')),
                      ),
                      if (_kind != 'live' && widget.title.isNotEmpty)
                        OutlinedButton.icon(
                          onPressed: () {
                            searchRequest.value = seriesName(widget.title);
                            appRouter.go('/search');
                          },
                          icon: const Icon(Icons.search_rounded, size: 18),
                          label: Text(tr('Chercher sur les autres sources')),
                        ),
                    ],
                  ),
                ),
              )
            : detail == null
            ? const SizedBox.shrink()
            : _isMatch
            ? SingleChildScrollView(
                padding: pagePadding(context, top: 24),
                child: MatchHeader(
                  match: _match,
                  busy: _busy,
                  actions: _buildMatchActions(detail),
                ),
              )
            : RefreshIndicator(
                color: Look.accent,
                backgroundColor: Look.surface,
                onRefresh: _refresh,
                child: NotificationListener<ScrollNotification>(
                  onNotification: (scroll) {
                    if (scroll.depth == 0 &&
                        scroll.metrics.axis == Axis.vertical) {
                      // The poster and the title beside it.
                      _titleGone.value = scroll.metrics.pixels > 230;
                    }
                    return false;
                  },
                  child: PageSlivers(
                    padding: pagePadding(context, top: 24),
                    slivers: [
                      _still(
                        Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            _DetailHeader(
                              title: _displayTitle,
                              image: _image,
                              source: _source,
                              kind: _kind,
                              flight: _flight,
                              info: detail.info,
                              actions: _buildActions(detail),
                            ),
                            const SizedBox(height: 24),
                            if (_busy) ...[
                              const SizedBox(height: 18),
                              LinearProgressIndicator(
                                color: Look.accent,
                                backgroundColor: Look.surfaceAlt,
                              ),
                            ],
                            const SizedBox(height: 30),
                          ],
                        ),
                      ),
                      if (detail.kind == 'series' ||
                          detail.kind == 'anime' ||
                          detail.seasons.isNotEmpty)
                        ..._buildSeries(detail)
                      else if (detail.kind != 'live' || detail.players.isEmpty)
                        _still(_buildPlayers(detail)),
                      _still(
                        Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            const SizedBox(height: 30),
                            _MediaOverview(info: detail.info, source: _source),
                            if (_similar.isNotEmpty) ...[
                              const SizedBox(height: 24),
                              Rail(
                                title: tr('Dans le même genre'),
                                gutter: 0,
                                itemCount: _similar.length,
                                itemBuilder: (context, index) {
                                  final card = _similar[index];
                                  return PosterCard(
                                    card: card,
                                    image: card.image,
                                    title: card.title,
                                    onTap: () => context.push(
                                      Uri(
                                        path: '/detail',
                                        queryParameters: {
                                          'source': card.source,
                                          'url': card.url,
                                          'kind': card.kind,
                                          'title': card.title,
                                          'image': card.image,
                                        },
                                      ).toString(),
                                    ),
                                  );
                                },
                              ),
                            ],
                          ],
                        ),
                      ),
                    ],
                  ),
                ),
              ),
      ),
    );
  }

  final _titleGone = ValueNotifier(false);

  /// Given by the poster that led here.
  final Object? _flight = PosterFlight.land();

  /// A part of the page, drawn once and then moved.
  static Widget _still(Widget child) =>
      SliverToBoxAdapter(child: RepaintBoundary(child: child));

  List<String> _movieLanguages(MediaDetail detail) => <String>{
    for (final player in detail.players)
      if (player.language.isNotEmpty) player.language,
  }.toList()..sort();

  List<PlayOption> _moviePlayers(MediaDetail detail) {
    final language = _playerLanguage;
    if (language == null) return detail.players;
    return detail.players
        .where((player) => player.language == language)
        .toList();
  }

  PlaybackMetadata _movieMetadata(MediaDetail detail) => detail.kind == 'live'
      // Not resumable, but the player can ask for fresh links.
      ? PlaybackMetadata(seriesUrl: _url)
      : PlaybackMetadata(
          seriesTitle: _title,
          seasonTitle: 'Movie',
          episodeTitle: _title,
          seriesUrl: _url,
          seasonUrl: _url,
          episodeUrl: _url,
          image: _image,
          genres: detail.info.genres,
        );

  final _mainFocus = FocusNode(debugLabel: 'play');
  bool _mainReady = false;

  /// The main button sleeps until the episodes are there, and a sleeping
  /// button is refused the focus: it is given once, when the button wakes up,
  /// unless something else was chosen meanwhile.
  void _focusMain(bool ready) {
    if (ready == _mainReady) return;
    _mainReady = ready;
    if (!ready) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _mainFocus.context == null) return;
      final scope = FocusScope.of(context);
      final chosen = scope.focusedChild;
      if (chosen == null || chosen.context == null) _mainFocus.requestFocus();
    });
  }

  /// Play, download and follow, always visible next to the poster.
  Widget? _buildActions(MediaDetail detail) {
    if (detail.kind == 'live') {
      if (detail.players.isEmpty) return null;
      return Wrap(
        spacing: 10,
        runSpacing: 10,
        children: [
          FilledButton.icon(
            autofocus: true,
            onPressed: _busy ? null : _playMain,
            icon: const Icon(Icons.play_arrow_rounded, size: 22),
            label: Text(tr('Regarder')),
          ),
        ],
      );
    }
    final episode = _isSeries ? _currentEpisode : null;
    if (_isSeries && episode == null && !_seasonLoading) return null;
    if (!_isSeries && detail.players.isEmpty) return null;
    final last = _lastWatched;
    final resuming = _isSeries
        ? last != null && last.seasonTitle == _season?.title
        : last != null && last.position > 30 && !last.watched;
    final next = _isSeries ? _seasonToStart : null;
    final verb = resuming ? tr('Reprendre') : tr('Lecture');
    final trailer = detail.info.trailerUrl.trim();
    final ready = !_busy && (!_isSeries || episode != null);
    _focusMain(ready);
    final left = _leftToWatch(detail, next == null ? episode : null);
    final buttons = Wrap(
      spacing: 10,
      runSpacing: 10,
      children: [
        FilledButton.icon(
          focusNode: _mainFocus,
          autofocus: true,
          onPressed: ready ? _playMain : null,
          icon: const Icon(Icons.play_arrow_rounded, size: 22),
          label: Text(
            next != null
                ? '${tr('Continuer')} · ${_shortSeason(next.title)}'
                : episode == null
                ? verb
                : '$verb · ${_shortEpisode(episode.title)}',
          ),
        ),
        if (!_isSeries)
          ValueListenableBuilder(
            valueListenable: _downloads,
            builder: (context, _, _) {
              final job = _jobOf(null);
              final page = _filmPage;
              void ask() =>
                  _downloadAny(_moviePlayers(detail), _filmName, page);
              return OutlinedButton.icon(
                onPressed: _busy
                    ? null
                    : job == null
                    ? ask
                    : () => _openDownload(job, page, ask),
                icon: DownloadMark(job, size: 18),
                label: Text(downloadLabel(job)),
              );
            },
          ),
        OutlinedButton.icon(
          onPressed: _toggleFollowing,
          icon: PopSwitch(
            on: _following,
            child: Icon(
              _following ? Icons.check_rounded : Icons.add_rounded,
              size: 18,
              color: _following ? Look.accent : null,
            ),
          ),
          label: Text(tr('Ma liste')),
        ),
        if (!_isSeries)
          OutlinedButton.icon(
            onPressed: () => _mark([_title], watched: !_filmWatched),
            icon: Icon(
              _filmWatched
                  ? Icons.check_circle_rounded
                  : Icons.check_circle_outline_rounded,
              size: 18,
              color: _filmWatched ? AppColors.success : null,
            ),
            label: Text(_filmWatched ? tr('Vu') : tr('Marquer comme vu')),
          ),
        if (trailer.isNotEmpty)
          OutlinedButton.icon(
            onPressed: () => _openTrailer(trailer),
            icon: const Icon(Icons.smart_display_outlined, size: 18),
            label: Text(tr('Bande-annonce')),
          ),
        if (_languageOf(_source).isNotEmpty)
          OutlinedButton.icon(
            onPressed: _busy ? null : _switchLanguage,
            icon: const Icon(Icons.translate_rounded, size: 18),
            label: Text(
              _languageOf(_source) == 'en'
                  ? tr('Regarder en français')
                  : tr('Regarder en anglais'),
            ),
          ),
      ],
    );
    if (left == null) return buttons;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        buttons,
        const SizedBox(height: 10),
        EndClock(
          left: left,
          style: Theme.of(context).textTheme.bodyMedium
              ?.copyWith(color: AppColors.text.withValues(alpha: 0.78)),
        ),
      ],
    );
  }

  /// What the main button has to play; null when the length is not known.
  Duration? _leftToWatch(MediaDetail detail, EpisodeOption? episode) {
    if (_isSeries && episode == null) return null;
    final (position, length) = _isSeries
        ? switch (_progress[episode!.title]) {
            final point? when !point.watched => (
              point.position,
              point.duration,
            ),
            _ => (0.0, 0.0),
          }
        : switch (_lastWatched) {
            final last? when !last.watched => (last.position, last.duration),
            _ => (0.0, 0.0),
          };
    final seconds = length > 0
        ? length - position
        : minutesIn(cleanFact(detail.info.runtime)) * 60;
    return seconds < 60 ? null : Duration(seconds: seconds.round());
  }

  /// A live stream: the viewer picks one of its real streams, then it plays.
  /// [only]: the places of the players of one channel. Even a single stream is
  /// shown, and only the streams of that channel are handed to the player so a
  /// failure can never jump to another channel of the match.
  Future<void> _pickQuality(MediaDetail detail, {List<int>? only}) async {
    final players = detail.players;
    if (_busy) return;
    if (players.isEmpty) {
      _snack(tr('Aucun lecteur disponible pour ce titre.'));
      return;
    }
    final places = only ?? [for (var i = 0; i < players.length; i++) i];
    if (places.isEmpty) {
      _snack(tr('Aucun flux disponible pour cette chaîne.'));
      return;
    }
    // A channel served by both beIN MENA and YacineTV shows one group per
    // source: the first one is the recommended source, put forward by Rust.
    final groups = <String, List<int>>{};
    for (final index in places) {
      groups
          .putIfAbsent(sourceOfPlayer(players[index].name), () => [])
          .add(index);
    }
    final hasSource = groups.keys.any((source) => source.isNotEmpty);
    final recommended = groups.keys.firstWhere(
      (source) => source.isNotEmpty,
      orElse: () => '',
    );
    List<Widget> qualityTiles(BuildContext sheetContext) {
      final tiles = <Widget>[];
      for (final entry in groups.entries) {
        final source = entry.key;
        final indices = entry.value;
        if (hasSource && source.isNotEmpty) {
          tiles.add(
            Padding(
              padding: const EdgeInsets.fromLTRB(12, 8, 12, 4),
              child: Text(
                source == recommended
                    ? tr('Recommandé : {0}', [source])
                    : tr('Autre source : {0}', [source]),
                style: Theme.of(context).textTheme.titleMedium?.copyWith(
                  color: source == recommended
                      ? Look.accent
                      : AppColors.muted,
                ),
              ),
            ),
          );
        }
        for (final index in indices) {
          tiles.add(
            ListTile(
              autofocus: index == places.first,
              leading: const Icon(Icons.play_arrow_rounded),
              title: Text(
                hasSource
                    ? qualityOfPlayer(players[index].name)
                    : players[index].name,
              ),
              subtitle: Text(
                aboutQuality(heightInName(players[index].name)),
              ),
              onTap: () => Navigator.pop(sheetContext, index),
            ),
          );
        }
      }
      return tiles;
    }

    final chosen = await showModalBottomSheet<int>(
      context: context,
      backgroundColor: Look.surface,
      showDragHandle: true,
      builder: (sheetContext) => SafeArea(
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(12, 0, 12, 20),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(12, 0, 12, 10),
                child: Text(
                  tr('Choisis le flux'),
                  style: Theme.of(context).textTheme.titleLarge,
                ),
              ),
              ...qualityTiles(sheetContext),
            ],
          ),
        ),
      ),
    );
    if (chosen == null || !mounted) return;
    final selected = only == null
        ? players
        : [for (final place in places) players[place]];
    final start = only == null ? chosen : places.indexOf(chosen);
    await _startPlayback(
      selected,
      _displayTitle,
      start,
      metadata: _movieMetadata(detail),
    );
  }

  /// A match known by its two teams has a page of its own.
  bool get _isMatch => _kind == 'live' && _match.hasTeams;

  /// Before the kick-off: be told, the notification comes back to this page.
  Widget? get _matchBell {
    final reminder = matchReminder(
      home: _match.homeTeam,
      away: _match.awayTeam,
      channels: _match.channels,
      start: _match.start,
      page: matchPage(
        SportMatch(
          home: _match.homeTeam,
          away: _match.awayTeam,
          homeLogo: _match.homeLogo,
          awayLogo: _match.awayLogo,
          championship: _match.championship,
          channels: [if (_match.channels.isNotEmpty) _match.channels],
          start: _match.start,
          end: _match.end,
          source: _source,
          url: _url,
          homeScore: _match.homeScore,
          awayScore: _match.awayScore,
        ),
      ),
      now: DateTime.now(),
    );
    return reminder == null ? null : ReminderBell(reminder, wide: true);
  }

  Widget _withBell(Widget actions) {
    final bell = _matchBell;
    if (bell == null) return actions;
    return Column(children: [actions, const SizedBox(height: 14), bell]);
  }

  /// One button for each channel that broadcasts the match.
  Widget _buildMatchActions(MediaDetail detail) {
    final players = detail.players;
    if (players.isEmpty) {
      if (_source == guideSource && _match.channels.trim().isEmpty) {
        return _withBell(
          Column(
            children: [
              Text(
                tr('Chaîne à confirmer'),
                style: Theme.of(context).textTheme.titleLarge,
              ),
              const SizedBox(height: 8),
              Text(
                tr('beIN ne l’annonce pas pour l’instant.'),
                textAlign: TextAlign.center,
                style: Theme.of(context).textTheme.bodyMedium
                    ?.copyWith(color: AppColors.text.withValues(alpha: 0.72)),
              ),
            ],
          ),
        );
      }
      return _withBell(MatchNotice(match: _match, onRetry: _load));
    }
    final channels = groupChannels([for (final one in players) one.name]);
    return _withBell(
      Wrap(
        alignment: WrapAlignment.center,
        spacing: 12,
        runSpacing: 12,
        children: [
          for (final (index, (name, places)) in channels.indexed)
            FilledButton.icon(
              autofocus: index == 0,
              onPressed: _busy
                  ? null
                  : () => _pickQuality(detail, only: places),
              icon: const Icon(Icons.play_arrow_rounded, size: 24),
              label: Text(
                channels.length == 1 && _source != guideSource
                    ? tr('Regarder')
                    : name,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
              ),
              style: FilledButton.styleFrom(minimumSize: const Size(190, 52)),
            ),
        ],
      ),
    );
  }

  Widget _buildPlayers(MediaDetail detail) {
    if (detail.players.isEmpty) {
      return EmptyState(
        icon: Icons.tv_off_rounded,
        title: tr('Aucun lecteur trouvé'),
        message: tr(
          'Cette source ne propose pas de flux lisible pour ce titre.',
        ),
      );
    }
    final languages = _movieLanguages(detail);
    final players = _moviePlayers(detail);
    final metadata = _movieMetadata(detail);
    final choices = LivePlayerList(
      source: _source,
      players: players,
      onPick: _busy
          ? null
          : (player) => _startPlayback(
              players,
              _title,
              players.indexOf(player),
              metadata: metadata,
            ),
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (languages.length > 1) ...[
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              ChoiceChip(
                label: Text(tr('Toutes les langues')),
                selected: _playerLanguage == null,
                onSelected: (_) => setState(() => _playerLanguage = null),
              ),
              for (final language in languages)
                ChoiceChip(
                  label: Text(_languageLabel(language)),
                  selected: _playerLanguage == language,
                  onSelected: (_) => setState(() => _playerLanguage = language),
                ),
            ],
          ),
          const SizedBox(height: 16),
        ],
        // Only a fallback: they are tried automatically.
        TextButton.icon(
          onPressed: () => setState(() => _showPlayerList = !_showPlayerList),
          icon: Icon(
            _showPlayerList
                ? Icons.expand_less_rounded
                : Icons.expand_more_rounded,
            size: 18,
          ),
          label: Text(tr('Choisir un lecteur')),
        ),
        if (_showPlayerList) ...[const SizedBox(height: 10), choices],
      ],
    );
  }

  List<Widget> _buildSeries(MediaDetail detail) {
    if (detail.seasons.isEmpty) {
      return [
        _still(
          EmptyState(
            icon: Icons.tv_off_rounded,
            title: tr('Aucune saison'),
            message: tr('Cette série ne contient pas de saison accessible.'),
          ),
        ),
      ];
    }
    final season = _season;
    return [
      _still(_buildSeasonChoice(detail)),
      if (season != null)
        ..._buildSeason(season)
      else
        _still(
          // As tall as a list: the page does not jump when it arrives.
          ConstrainedBox(
            constraints: BoxConstraints(
              minHeight: MediaQuery.sizeOf(context).height * 0.6,
            ),
            child: Align(
              alignment: Alignment.topCenter,
              child: _seasonError == null
                  ? const _GhostEpisodes()
                  : EmptyState(
                      icon: Icons.cloud_off_rounded,
                      title: tr('Saison indisponible'),
                      message: _seasonError!,
                      action: FilledButton.icon(
                        onPressed: () {
                          final season = _selectedSeason;
                          if (season != null) _loadSeason(season);
                        },
                        icon: const Icon(Icons.refresh_rounded, size: 18),
                        label: Text(tr('Réessayer')),
                      ),
                    ),
            ),
          ),
        ),
    ];
  }

  String _seasonKey(String season) => '$_source|$_title|$season';

  /// Only known once its episodes were seen: it is kept for the next time.
  void _keepFinished(SeasonDetail season) {
    final names = {for (final one in _episodes) one.title};
    if (names.isEmpty) return;
    final over = names.every((name) => _progress[name]?.watched ?? false);
    final done = prefs.seasonsDone;
    final key = _seasonKey(season.title);
    if (over ? !done.add(key) : !done.remove(key)) return;
    unawaited(prefs.set('seasons.done', done.toList(), quietly: true));
  }

  Widget _buildSeasonChoice(MediaDetail detail) {
    final finished = prefs.seasonsDone;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        // On two lines when large letters leave no room beside the title.
        SizedBox(
          width: double.infinity,
          child: Wrap(
            alignment: WrapAlignment.spaceBetween,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    tr('Épisodes'),
                    style: Theme.of(context).textTheme.titleLarge,
                  ),
                  if (_episodes.length > 1) ...[
                    const SizedBox(width: 4),
                    IconButton(
                      tooltip: prefs.lastFirst
                          ? tr('Premier épisode en haut')
                          : tr('Dernier épisode en haut'),
                      onPressed: () async {
                        await prefs.set(
                          'episodes.last',
                          !prefs.lastFirst,
                          quietly: true,
                        );
                        if (mounted) setState(() {});
                      },
                      icon: Icon(
                        Icons.swap_vert_rounded,
                        size: 22,
                        color: prefs.lastFirst ? Look.accent : AppColors.muted,
                      ),
                    ),
                  ],
                ],
              ),
              if (_episodes.length > 1)
                ValueListenableBuilder(
                  valueListenable: _downloads,
                  builder: (context, _, _) {
                    final all = _episodes.every(
                      (episode) => _jobOf(episode)?.status == 'completed',
                    );
                    return TextButton.icon(
                      onPressed: _busy ? null : _downloadWholeSeason,
                      icon: Icon(
                        all
                            ? Icons.download_done_rounded
                            : Icons.download_for_offline_rounded,
                        size: 18,
                        color: all ? AppColors.success : null,
                      ),
                      label: Text(
                        all
                            ? tr('Saison téléchargée')
                            : tr('Télécharger la saison'),
                      ),
                    );
                  },
                ),
            ],
          ),
        ),
        const SizedBox(height: 14),
        if (detail.seasons.length > 1) ...[
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final season in detail.seasons)
                ChoiceChip(
                  label: Text(_shortSeason(season.title)),
                  // In place of the check of what is selected.
                  showCheckmark: false,
                  avatar: finished.contains(_seasonKey(season.title))
                      ? const Icon(
                          Icons.check_circle_rounded,
                          size: 18,
                          color: AppColors.success,
                        )
                      : null,
                  selected: season == _selectedSeason,
                  onSelected: _busy
                      ? null
                      : (_) {
                          if (season != _selectedSeason) {
                            _loadSeason(season);
                          }
                        },
                ),
            ],
          ),
          const SizedBox(height: 16),
        ],
      ],
    );
  }

  /// "From - Saison 2" under the title "From" is just "Saison 2".
  String _shortSeason(String title) {
    var short = title;
    final series = _displayTitle;
    if (series.isNotEmpty &&
        short.length > series.length &&
        short.toLowerCase().startsWith(series.toLowerCase())) {
      final rest = short
          .substring(series.length)
          .replaceFirst(RegExp(r'^[\s:–-]+'), '');
      if (rest.isNotEmpty) short = rest;
    }
    return trName(short);
  }

  List<Widget> _buildSeason(SeasonDetail season) {
    final groups = season.groups;
    final groupIndex = groups.isEmpty
        ? 0
        : _languageIndex.clamp(0, groups.length - 1);
    final episodes = _episodes;
    final current = _lastWatched == null ? null : _currentEpisode;
    final seen = episodes
        .where((one) => _progress[one.title]?.watched ?? false)
        .length;
    final wanted = plain(_episodeSearch.text).trim();
    final long = episodes.length > _slice;
    final slices = (episodes.length / _slice).ceil();
    final lastFirst = prefs.lastFirst;
    final slice =
        (_sliceShown ??
                (current != null
                    ? episodes.indexOf(current) ~/ _slice
                    : lastFirst
                    ? slices - 1
                    : 0))
            .clamp(0, slices == 0 ? 0 : slices - 1);
    // A long season is shown by parts: hundreds of rows at once are slow.
    final part = wanted.isNotEmpty
        ? episodes
              .where((episode) => matchesEpisode(episode.title, wanted))
              .take(_slice)
              .toList()
        : long
        ? episodes.skip(slice * _slice).take(_slice).toList()
        : episodes;
    final visible = lastFirst ? part.reversed.toList() : part;
    return [
      _still(
        Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (groups.length > 1) ...[
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (var index = 0; index < groups.length; index++)
                    ChoiceChip(
                      label: Text(_languageLabel(groups[index].language)),
                      selected: index == groupIndex,
                      onSelected: (_) =>
                          _pickVersion(index, groups[index].language),
                    ),
                ],
              ),
              const SizedBox(height: 16),
            ],
            if (episodes.isEmpty)
              Text(tr('Aucun épisode trouvé pour cette saison.'))
            else ...[
              if (seen > 0) ...[
                Row(
                  children: [
                    Text(
                      trCount(
                        seen,
                        '{0} épisode vu sur {1}',
                        '{0} épisodes vus sur {1}',
                        [episodes.length],
                      ),
                      style: Theme.of(context).textTheme.labelMedium,
                    ),
                    const SizedBox(width: 14),
                    Flexible(
                      child: ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 260),
                        child: LinearProgressIndicator(
                          value: seen / episodes.length,
                          minHeight: 5,
                          borderRadius: BorderRadius.circular(3),
                          color: seen == episodes.length
                              ? AppColors.success
                              : Look.accent,
                          backgroundColor: Look.surfaceAlt,
                        ),
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 14),
              ],
              if (episodes.length > 24) ...[
                TextField(
                  controller: _episodeSearch,
                  onChanged: (_) => setState(() {}),
                  decoration: InputDecoration(
                    hintText: tr('Numéro ou nom de l’épisode'),
                    prefixIcon: const Icon(Icons.search_rounded),
                    suffixIcon: _episodeSearch.text.isEmpty
                        ? null
                        : IconButton(
                            tooltip: tr('Effacer'),
                            onPressed: () => setState(_episodeSearch.clear),
                            icon: const Icon(Icons.close_rounded),
                          ),
                  ),
                ),
                const SizedBox(height: 12),
              ],
              if (long && wanted.isEmpty) ...[
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    for (final part in [
                      for (var part = 0; part < slices; part++)
                        lastFirst ? slices - 1 - part : part,
                    ])
                      ChoiceChip(
                        label: Text(
                          '${part * _slice + 1}-'
                          '${((part + 1) * _slice).clamp(0, episodes.length)}',
                        ),
                        showCheckmark: false,
                        selected: part == slice,
                        onSelected: (_) => setState(() => _sliceShown = part),
                      ),
                  ],
                ),
                const SizedBox(height: 14),
              ],
              if (visible.isEmpty) Text(tr('Aucun résultat')),
            ],
          ],
        ),
      ),
      SliverColumns(
        itemCount: visible.length,
        minWidth: 420,
        spacing: 12,
        runSpacing: 8,
        itemBuilder: (context, index) {
          final episode = visible[index];
          return _EpisodeTile(
            title: _episodeLabel(episode.title),
            progress: _progress[episode.title],
            current: identical(episode, current),
            enabled: !_busy,
            download: ValueListenableBuilder(
              valueListenable: _downloads,
              builder: (context, _, _) {
                final job = _jobOf(episode);
                void ask() =>
                    _openEpisode(episode, action: _EpisodeAction.download);
                return IconButton(
                  tooltip: downloadLabel(job),
                  onPressed: _busy
                      ? null
                      : job == null
                      ? ask
                      : () => _openDownload(job, _episodePage(episode), ask),
                  icon: DownloadMark(job),
                );
              },
            ),
            onAction: (action) => switch (action) {
              _EpisodeAction.markWatched => _mark([
                episode.title,
              ], watched: true),
              _EpisodeAction.markUnwatched => _mark([
                episode.title,
              ], watched: false),
              _EpisodeAction.markUntilHere => _mark([
                for (final one in episodes.take(episodes.indexOf(episode) + 1))
                  one.title,
              ], watched: true),
              _ => _openEpisode(episode, action: action),
            },
          );
        },
      ),
    ];
  }
}

enum _EpisodeAction {
  play,
  download,
  choosePlayer,
  markWatched,
  markUnwatched,
  markUntilHere,
}

/// A number designates the episode; words are looked for in the name.
@visibleForTesting
bool matchesEpisode(String title, String wanted) {
  final number = int.tryParse(wanted);
  if (number == null) return plain(title).contains(plain(wanted));
  return RegExp(r'\d+')
      .allMatches(title)
      .take(1)
      .any((match) => int.tryParse(match[0]!) == number);
}

String _episodeLabel(String title) => trName(
  title.replaceFirst(RegExp(r'^[EÉ]pisode\b', caseSensitive: false), 'Épisode'),
);

/// "Episode 3 - Choosing Day" on a button is just "Épisode 3".
String _shortEpisode(String title) {
  final match = RegExp(
    r'^[EÉ]pisode\s+\d+',
    caseSensitive: false,
  ).firstMatch(title.trim());
  final short = _episodeLabel(match?.group(0) ?? title.trim());
  return short.length > 32 ? '${short.substring(0, 31)}…' : short;
}

/// The shape of the episodes while a season is being read.
class _GhostEpisodes extends StatelessWidget {
  const _GhostEpisodes();

  @override
  Widget build(BuildContext context) => Semantics(
    label: tr('Chargement des épisodes…'),
    child: Ghosts(
      child: ColumnsLayout(
        children: [
          for (var index = 0; index < 8; index++)
            Padding(
              padding: const EdgeInsets.only(bottom: 8),
              child: Container(
                height: 56,
                padding: const EdgeInsets.symmetric(horizontal: 16),
                decoration: BoxDecoration(
                  color: Look.surface,
                  borderRadius: BorderRadius.circular(14),
                ),
                child: Row(
                  children: [
                    Container(
                      width: 22,
                      height: 22,
                      decoration: BoxDecoration(
                        color: Look.surfaceAlt,
                        shape: BoxShape.circle,
                      ),
                    ),
                    const SizedBox(width: 12),
                    Flexible(
                      child: Container(
                        width: 110.0 + index % 3 * 34,
                        height: 12,
                        decoration: BoxDecoration(
                          color: Look.surfaceAlt,
                          borderRadius: BorderRadius.circular(6),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
        ],
      ),
    ),
  );
}

/// One click plays; download and the choice of a player stay one step away.
class _EpisodeTile extends StatelessWidget {
  const _EpisodeTile({
    required this.title,
    required this.progress,
    required this.current,
    required this.enabled,
    required this.download,
    required this.onAction,
  });

  final String title;
  final ResumeInfo? progress;
  final bool current;
  final bool enabled;
  final Widget download;
  final ValueChanged<_EpisodeAction> onAction;

  @override
  Widget build(BuildContext context) {
    final point = progress;
    final watched = point?.watched ?? false;
    final ratio = point == null || watched || point.duration <= 0
        ? 0.0
        : (point.position / point.duration).clamp(0.0, 1.0);
    final left = ratio > 0
        ? ((point!.duration - point.position) / 60).round()
        : 0;
    final note = left > 0
        ? tr('Reste {0} min', [left])
        : current && !watched
        ? tr('À suivre')
        : '';
    return Material(
      color: current
          ? Look.surfaceAlt
          : watched
          ? Color.lerp(Look.surface, Look.bg, 0.7)
          : Look.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(14),
        side: BorderSide(
          color: current ? Look.accent : AppColors.borderSoft,
          width: current ? 1.5 : 1,
        ),
      ),
      // Cutting the corners is slow: only the progress bar needs it.
      clipBehavior: ratio > 0 ? Clip.antiAlias : Clip.none,
      child: InkWell(
        borderRadius: BorderRadius.circular(14),
        onTap: enabled ? () => onAction(_EpisodeAction.play) : null,
        child: Column(
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 6, 6, 6),
              child: Row(
                children: [
                  Icon(
                    watched
                        ? Icons.check_circle_rounded
                        : Icons.play_circle_outline_rounded,
                    color: watched ? AppColors.success : Look.accent,
                    size: 22,
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          title,
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                          style: Theme.of(context).textTheme.bodyLarge
                              ?.copyWith(
                                color: watched ? AppColors.muted : null,
                              ),
                        ),
                        if (note.isNotEmpty)
                          Text(
                            note,
                            style: Theme.of(context).textTheme.labelMedium
                                ?.copyWith(color: current ? Look.accent : null),
                          ),
                      ],
                    ),
                  ),
                  download,
                  PopupMenuButton<_EpisodeAction>(
                    tooltip: tr('Options'),
                    enabled: enabled,
                    color: Look.surfaceAlt,
                    onSelected: onAction,
                    icon: const Icon(Icons.more_vert_rounded, size: 20),
                    itemBuilder: (context) => [
                      for (final (action, label) in [
                        (_EpisodeAction.choosePlayer, tr('Choisir un lecteur')),
                        watched
                            ? (
                                _EpisodeAction.markUnwatched,
                                tr('Marquer comme non vu'),
                              )
                            : (
                                _EpisodeAction.markWatched,
                                tr('Marquer comme vu'),
                              ),
                        (
                          _EpisodeAction.markUntilHere,
                          tr('Tout marquer comme vu jusqu’ici'),
                        ),
                      ])
                        PopupMenuItem(value: action, child: Text(label)),
                    ],
                  ),
                ],
              ),
            ),
            if (ratio > 0)
              LinearProgressIndicator(
                value: ratio,
                minHeight: 3,
                color: Look.accent,
                backgroundColor: Look.surfaceAlt,
              ),
          ],
        ),
      ),
    );
  }
}

String _languageLabel(String language) {
  return switch (language.toLowerCase()) {
    'default' => tr('Par défaut'),
    'vostfr' => 'VOSTFR',
    'vf' => 'VF',
    'sub' => tr('Sous-titré anglais'),
    'dub' => tr('Doublé anglais'),
    _ => language,
  };
}

class _MediaOverview extends StatelessWidget {
  const _MediaOverview({required this.info, required this.source});

  final MediaInfo info;
  final String source;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (info.originalTitle.isNotEmpty) ...[
          Text(
            tr('Titre original : {0}', [info.originalTitle]),
            style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
          ),
          const SizedBox(height: 10),
        ],
        if (info.directors.isNotEmpty) ...[
          Text(
            tr('Réalisation : {0}', [info.directors.join(', ')]),
            style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
          ),
          const SizedBox(height: 8),
        ],
        if (info.cast.isNotEmpty) ...[
          Text(
            tr('Avec : {0}', [info.cast.join(', ')]),
            style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
          ),
          const SizedBox(height: 8),
        ],
        if (info.languages.isNotEmpty) ...[
          Text(
            tr('Langues : {0}', [info.languages.join(', ')]),
            style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
          ),
          const SizedBox(height: 8),
        ],
        Text(
          tr('Source : {0}', [source]),
          style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
        ),
      ],
    );
  }
}

class _DetailHeader extends StatelessWidget {
  const _DetailHeader({
    required this.title,
    required this.image,
    required this.source,
    required this.kind,
    this.info,
    this.actions,
    this.flight,
  });

  /// See [PosterFlight].
  final Object? flight;

  final String title;
  final String image;
  final String source;
  final String kind;
  final MediaInfo? info;
  final Widget? actions;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final info = this.info;
    final isLive = kind == 'live';
    final wide = MediaQuery.sizeOf(context).width >= 760;
    final posterWidth = wide ? 250.0 : 124.0;
    final quiet = AppColors.text.withValues(alpha: 0.78);
    final factStyle = textTheme.bodyMedium?.copyWith(color: quiet);
    final picture = PosterImage(
      image: image,
      title: title,
      decodeWidth: 640,
      icon: kind == 'series' || kind == 'anime'
          ? Icons.tv_rounded
          : isLive
          ? Icons.sports_soccer_rounded
          : Icons.movie_rounded,
    );
    final tag = flight;
    final poster = DecoratedBox(
      decoration: const BoxDecoration(
        boxShadow: [
          BoxShadow(
            color: Color(0x99000000),
            blurRadius: 36,
            offset: Offset(0, 14),
          ),
        ],
      ),
      child: ClipRRect(
        borderRadius: BorderRadius.circular(12),
        child: SizedBox(
          width: posterWidth,
          height: posterWidth * 1.5,
          child: Stack(
            fit: StackFit.expand,
            children: [
              if (tag == null)
                picture
              else
                Hero(
                  tag: tag,
                  flightShuttleBuilder: PosterFlight.shuttle,
                  child: picture,
                ),
              if (image.isNotEmpty && !isLive && !isTv)
                Tooltip(
                  message: tr('Voir l’affiche en grand'),
                  child: Material(
                    type: MaterialType.transparency,
                    child: InkWell(
                      canRequestFocus: false,
                      onTap: () => _showPoster(context, image, title),
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
    final facts = Wrap(
      spacing: 16,
      runSpacing: 8,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        Text(_kindLabel(kind), style: factStyle),
        if (info != null) ...[
          if (cleanFact(info.year).isNotEmpty)
            Text(cleanFact(info.year), style: factStyle),
          if (cleanFact(info.runtime).isNotEmpty)
            Text(cleanFact(info.runtime), style: factStyle),
          if (info.genres.take(3).join(', ').isNotEmpty)
            Text(info.genres.take(3).join(', '), style: factStyle),
        ],
        if (info != null && cleanFact(info.rating).isNotEmpty)
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(Icons.star_rounded, size: 17, color: Look.accent),
              const SizedBox(width: 4),
              Text(cleanFact(info.rating), style: factStyle),
            ],
          ),
        if (info != null && cleanFact(info.quality).isNotEmpty)
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1),
            decoration: BoxDecoration(
              border: Border.all(color: quiet),
              borderRadius: BorderRadius.circular(4),
            ),
            child: Text(
              cleanFact(info.quality),
              style: factStyle?.copyWith(fontSize: 11),
            ),
          ),
      ],
    );
    final synopsis = cleanSynopsis(info?.synopsis ?? '');
    final heading = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          title,
          style: wide ? textTheme.displayMedium : textTheme.headlineSmall,
        ),
        const SizedBox(height: 12),
        facts,
      ],
    );
    final rest = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (actions != null) ...[const SizedBox(height: 22), actions!],
        if (synopsis.isNotEmpty) ...[
          const SizedBox(height: 22),
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 680),
            child: _Synopsis(synopsis),
          ),
        ],
        if (kind == 'live') ...[
          const SizedBox(height: 10),
          Text(
            tr('Regarder propose les qualités du direct.'),
            style: factStyle,
          ),
        ],
      ],
    );
    if (!wide) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [
              poster,
              const SizedBox(width: 18),
              Expanded(child: heading),
            ],
          ),
          rest,
        ],
      );
    }
    return Row(
      crossAxisAlignment: CrossAxisAlignment.end,
      children: [
        poster,
        const SizedBox(width: 40),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [heading, rest],
          ),
        ),
      ],
    );
  }
}

/// The whole poster, as large as the window. A click anywhere puts it away.
Future<void> _showPoster(BuildContext context, String image, String title) =>
    showGeneralDialog<void>(
      context: context,
      barrierDismissible: true,
      barrierLabel: tr('Fermer'),
      barrierColor: const Color(0xE6000000),
      transitionDuration: MediaQuery.disableAnimationsOf(context)
          ? Duration.zero
          : const Duration(milliseconds: 200),
      transitionBuilder: (context, animation, _, child) => FadeTransition(
        opacity: animation,
        child: ScaleTransition(
          scale: CurvedAnimation(
            parent: animation,
            curve: Curves.easeOutCubic,
          ).drive(Tween(begin: 0.92, end: 1)),
          child: child,
        ),
      ),
      pageBuilder: (context, _, _) => GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () => Navigator.pop(context),
        child: SafeArea(
          child: Padding(
            padding: const EdgeInsets.all(20),
            child: InteractiveViewer(
              maxScale: 4,
              child: Center(
                child: AspectRatio(
                  aspectRatio: 2 / 3,
                  child: ClipRRect(
                    borderRadius: BorderRadius.circular(14),
                    child: PosterImage(
                      image: image,
                      title: title,
                      decodeWidth: 1100,
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );

/// A long summary is cut, and opens on demand.
class _Synopsis extends StatefulWidget {
  const _Synopsis(this.text);

  final String text;

  @override
  State<_Synopsis> createState() => _SynopsisState();
}

class _SynopsisState extends State<_Synopsis> {
  static const _lines = 5;
  bool _whole = false;

  @override
  Widget build(BuildContext context) {
    final style = Theme.of(context).textTheme.bodyLarge;
    return LayoutBuilder(
      builder: (context, constraints) {
        final painter = TextPainter(
          text: TextSpan(text: widget.text, style: style),
          maxLines: _lines,
          textDirection: Directionality.of(context),
          textScaler: MediaQuery.textScalerOf(context),
        )..layout(maxWidth: constraints.maxWidth);
        final cut = painter.didExceedMaxLines;
        painter.dispose();
        return Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            AnimatedSize(
              duration: MediaQuery.disableAnimationsOf(context)
                  ? Duration.zero
                  : const Duration(milliseconds: 240),
              curve: Curves.easeOutCubic,
              alignment: Alignment.topLeft,
              child: Text(
                widget.text,
                maxLines: _whole ? null : _lines,
                overflow: _whole ? null : TextOverflow.ellipsis,
                style: style,
              ),
            ),
            if (cut)
              TextButton(
                style: TextButton.styleFrom(padding: EdgeInsets.zero),
                onPressed: () => setState(() => _whole = !_whole),
                child: Text(_whole ? tr('Réduire') : tr('Lire la suite')),
              ),
          ],
        );
      },
    );
  }
}

/// The page under the light of its poster.
class _LitPage extends StatelessWidget {
  const _LitPage({
    required this.image,
    required this.child,
    this.opposite = '',
  });

  final String image;

  /// Second light, from the right: the away team of a match.
  final String opposite;
  final Widget child;

  @override
  Widget build(BuildContext context) => Stack(
    children: [
      Positioned(
        left: 0,
        right: 0,
        top: 0,
        height: MediaQuery.sizeOf(context).height * 0.8,
        child: opposite.isEmpty
            ? AmbientLight(image: image)
            : MatchLight(home: image, away: opposite),
      ),
      Positioned.fill(child: SafeArea(child: child)),
    ],
  );
}

String _kindLabel(String kind) => switch (kind) {
  'movie' => tr('Film'),
  'series' => tr('Série'),
  'anime' => tr('Anime'),
  'live' => tr('Live TV'),
  _ => kind,
};
