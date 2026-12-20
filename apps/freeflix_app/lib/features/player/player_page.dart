import 'dart:async';
import 'dart:convert';

import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';
import 'package:media_kit/media_kit.dart';
import 'package:media_kit_video/media_kit_video.dart';

import '../../core/playback_session.dart';
import '../../design/tokens.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/anilist.dart' as anilist;
import '../../src/rust/api/media.dart';
import '../../src/rust/api/subtitles.dart';
import '../../src/rust/api/state.dart';
import '../../src/rust/api/stats.dart';

class PlayerPage extends StatefulWidget {
  const PlayerPage({
    super.key,
    required this.url,
    required this.title,
    this.headersJson = '',
    this.sessionId = '',
  });

  final String url;
  final String title;
  final String headersJson;
  final String sessionId;

  @override
  State<PlayerPage> createState() => _PlayerPageState();
}

class _PlayerPageState extends State<PlayerPage> {
  late final Player _player;
  late final VideoController _controller;
  StreamSubscription<String>? _errorSub;
  StreamSubscription<bool>? _completedSub;
  Timer? _advanceTimer;
  Timer? _progressTimer;
  bool _savingProgress = false;
  bool _subtitleBusy = false;
  bool _nextLookup = false;
  SubtitleOption? _selectedSubtitle;
  NextEpisode? _nextEpisode;
  String? _error;
  String? _status;
  Map<String, String> _headers = const {};
  List<StreamVariant> _variants = const [];
  String _selectedQuality = 'Auto';
  String _masterUrl = '';
  String _currentUrl = '';
  String _title = '';
  List<PlayOption> _players = const [];
  String _source = '';
  int _attemptIndex = -1;
  int _token = 0;
  bool _trying = false;
  bool _watchRecorded = false;
  String? _attemptError;
  Completer<String?>? _attemptWatcher;
  PlaybackMetadata _metadata = emptyPlaybackMetadata;

  @override
  void initState() {
    super.initState();
    final session = widget.sessionId.isEmpty
        ? null
        : PlaybackSessionStore.take(widget.sessionId);
    _title = (session?.title.isNotEmpty ?? false)
        ? session!.title
        : widget.title;
    _headers = _parseHeaders(widget.headersJson);
    _masterUrl = widget.url;
    _currentUrl = widget.url;
    _player = Player(
      configuration: const PlayerConfiguration(
        bufferSize: 64 * 1024 * 1024,
      ),
    );
    _controller = VideoController(_player);
    _errorSub = _player.stream.error.listen(_handleStreamError);
    _completedSub = _player.stream.completed.listen((completed) {
      if (completed) {
        _saveProgress();
        unawaited(_syncAniListCompleted());
        unawaited(_recordWatchOnce());
        unawaited(_prepareNextEpisode());
      }
    });
    if (session != null) {
      _players = session.players;
      _source = session.source;
      _metadata = session.metadata;
      _playSession(start: session.startIndex);
    } else if (widget.sessionId.isNotEmpty) {
      _error = 'Session de lecture introuvable. Reviens à la fiche pour relancer.';
    } else {
      _openDirect();
    }
  }

  String get _displayTitle => _title.isEmpty ? widget.title : _title;

  /// Mirror GoldenAnime progress to the linked AniList account, if any.
  ///
  /// The shared TUI flow advances AniList after an episode. We do the same
  /// here, but never rewind a progress that is already ahead (for example
  /// when replaying an earlier episode). Any missing token, network failure
  /// or invalid list entry is silently ignored: playback is never affected.
  Future<void> _syncAniListCompleted() async {
    if (_source != 'GoldenAnime') return;
    final url = _metadata.seriesUrl;
    if (!url.startsWith('anilist:')) return;
    final parts = url.split(':');
    if (parts.length < 2) return;
    final mediaId = int.tryParse(parts[1]);
    final episode = _episodeNumber(_metadata.episodeTitle);
    if (mediaId == null || episode == null || episode <= 0) return;
    try {
      final entries = await anilist
          .anilistContinue()
          .timeout(const Duration(seconds: 12));
      int? current;
      for (final entry in entries) {
        if (entry.mediaId == mediaId) {
          current = entry.progress;
          break;
        }
      }
      // Completed shows are absent from CURRENT; never create a lower
      // progress on them just because the user replayed an early episode.
      if (current == null || episode <= current) return;
      await anilist
          .anilistUpdateProgress(mediaId: mediaId, progress: episode)
          .timeout(const Duration(seconds: 12));
    } catch (_) {
      // AniList sync is best effort and must stay invisible to playback.
    }
  }

  /// Add one viewing event to the TUI's shared statistics journal.
  ///
  /// Called once per episode (on completion or when leaving after playback),
  /// never from the periodic progress timer.
  Future<void> _recordWatchOnce() async {
    if (_watchRecorded || !_metadata.resumable) return;
    if (_source == 'Live TV' || _source == 'live') return;
    _watchRecorded = true;
    try {
      await recordWatch(
        provider: _source,
        seriesTitle: _metadata.seriesTitle,
        genres: _metadata.genres,
      ).timeout(const Duration(seconds: 5));
    } catch (_) {
      // Statistics must never interrupt playback.
    }
  }

  int? _episodeNumber(String title) {
    final matches = RegExp(r'(\d+)').allMatches(title);
    if (matches.isEmpty) return null;
    return int.tryParse(matches.last.group(1) ?? '');
  }

  void _handleStreamError(String message) {
    if (!mounted) return;
    _attemptError = message;
    final watcher = _attemptWatcher;
    if (watcher != null && !watcher.isCompleted) watcher.complete(message);
    if (!_trying) {
      setState(() => _error = message);
      _scheduleNext();
    }
  }

  Future<void> _playSession({int start = 0}) async {
    if (_trying) return;
    if (_players.isEmpty) {
      setState(() {
        _error = 'Aucun lecteur disponible pour ce média.';
      });
      return;
    }
    final token = ++_token;
    final startIndex = start.clamp(0, _players.length - 1);
    _advanceTimer?.cancel();
    setState(() {
      _trying = true;
      _status = 'Préparation de la lecture…';
      _error = null;
      _variants = const [];
      _selectedQuality = 'Auto';
      _attemptError = null;
    });
    String? lastError;
    for (var index = startIndex; index < _players.length; index++) {
      if (!mounted || token != _token) return;
      setState(() {
        _attemptIndex = index;
        _status = 'Lecteur ${index + 1}/${_players.length}…';
        _error = null;
        _attemptError = null;
      });
      try {
        final stream = await resolvePlay(
          source: _source,
          option: _players[index],
        ).timeout(const Duration(seconds: 45));
        if (!mounted || token != _token) return;
        _headers = {
          for (final header in stream.headers) header.name: header.value,
        };
        _masterUrl = stream.url;
        _currentUrl = stream.url;
        setState(() => _status = 'Vérification du flux…');
        await _player
            .open(
              Media(
                stream.url,
                httpHeaders: _headers.isEmpty ? null : _headers,
              ),
            )
            .timeout(const Duration(seconds: 20));
        if (!mounted || token != _token) return;
        final failure = await _waitForAttemptOutcome(
          const Duration(seconds: 3),
        );
        if (!mounted || token != _token) return;
        if (failure == null) {
          setState(() {
            _trying = false;
            _status = '';
            _error = null;
            _selectedQuality = 'Auto';
          });
          _loadVariants();
          _startTracking();
          return;
        }
        lastError = failure;
      } catch (error) {
        if (!mounted || token != _token) return;
        lastError = '$error';
      }
    }
    if (!mounted || token != _token) return;
    setState(() {
      _trying = false;
      _status = '';
      _error =
          lastError ?? 'Aucun lecteur de cette source ne répond pour le moment.';
    });
  }

  Future<void> _startTracking() async {
    _progressTimer?.cancel();
    if (!_metadata.resumable ||
        _source == 'Live TV' ||
        _source == 'live') {
      return;
    }
    ResumeInfo? resume;
    try {
      resume = await episodeResume(
        provider: _source,
        seriesTitle: _metadata.seriesTitle,
        seasonTitle: _metadata.seasonTitle,
        episodeTitle: _metadata.episodeTitle,
      ).timeout(const Duration(seconds: 10));
    } catch (_) {
      resume = null;
    }
    if (!mounted) return;
    if (resume != null &&
        resume.position > 30 &&
        (resume.duration <= 0 ||
            resume.position / resume.duration < 0.95)) {
      await _player.seek(
        Duration(milliseconds: (resume.position * 1000).round()),
      );
    }
    await _saveProgress(
      positionOverride: resume?.position,
      durationOverride: resume?.duration,
    );
    _progressTimer = Timer.periodic(const Duration(seconds: 10), (_) {
      _saveProgress();
    });
  }

  Future<void> _saveProgress({
    double? positionOverride,
    double? durationOverride,
  }) async {
    if (!_metadata.resumable || _savingProgress) return;
    _savingProgress = true;
    try {
      final positionSeconds = positionOverride ??
          _player.state.position.inMilliseconds / 1000.0;
      final durationSeconds = durationOverride ??
          _player.state.duration.inMilliseconds / 1000.0;
      await savePlayback(
        state: PlaybackProgress(
          provider: _source,
          seriesTitle: _metadata.seriesTitle,
          seasonTitle: _metadata.seasonTitle,
          episodeTitle: _metadata.episodeTitle,
          seriesUrl: _metadata.seriesUrl,
          seasonUrl: _metadata.seasonUrl,
          episodeUrl: _metadata.episodeUrl,
          image: _metadata.image,
          position: positionSeconds,
          duration: durationSeconds,
        ),
      );
    } catch (_) {
      // Progress persistence must never interrupt playback.
    } finally {
      _savingProgress = false;
    }
  }

  Future<void> _openDirect() async {
    final token = ++_token;
    setState(() {
      _trying = true;
      _status = 'Ouverture…';
      _error = null;
      _variants = const [];
      _selectedQuality = 'Auto';
      _attemptError = null;
    });
    try {
      await _player
          .open(
            Media(
              widget.url,
              httpHeaders: _headers.isEmpty ? null : _headers,
            ),
          )
          .timeout(const Duration(seconds: 20));
      if (!mounted || token != _token) return;
      final failure = await _waitForAttemptOutcome(const Duration(seconds: 2));
      if (!mounted || token != _token) return;
      setState(() {
        _trying = false;
        _status = '';
        _error = failure;
      });
      if (failure == null) _loadVariants();
    } catch (error) {
      if (mounted && token == _token) {
        setState(() {
          _trying = false;
          _status = '';
          _error = '$error';
        });
      }
    }
  }

  Future<String?> _waitForAttemptOutcome(Duration duration) async {
    if (_attemptError != null) return _attemptError;
    final watcher = Completer<String?>();
    _attemptWatcher = watcher;
    final timer = Timer(duration, () {
      if (!watcher.isCompleted) watcher.complete(null);
    });
    final result = await watcher.future;
    timer.cancel();
    if (identical(_attemptWatcher, watcher)) _attemptWatcher = null;
    return result;
  }

  void _scheduleNext() {
    if (_players.isEmpty || _attemptIndex + 1 >= _players.length) return;
    _advanceTimer?.cancel();
    final message = _error;
    _advanceTimer = Timer(const Duration(milliseconds: 400), () {
      if (!mounted || _error != message) return;
      _playSession(start: _attemptIndex + 1);
    });
  }

  void _retry() {
    _advanceTimer?.cancel();
    if (_players.isNotEmpty) {
      _playSession(start: _attemptIndex < 0 ? 0 : _attemptIndex);
    } else {
      _openDirect();
    }
  }

  void _tryNext() {
    if (_attemptIndex + 1 < _players.length) {
      _playSession(start: _attemptIndex + 1);
    }
  }

  Future<void> _loadVariants() async {
    if (_masterUrl.isEmpty) return;
    try {
      final variants = await streamVariants(
        url: _masterUrl,
        headers: [
          for (final entry in _headers.entries)
            Header(name: entry.key, value: entry.value),
        ],
      ).timeout(const Duration(seconds: 20));
      if (!mounted) return;
      setState(() => _variants = variants);
    } catch (_) {
      // Native HLS variants are optional; playback stays usable.
    }
  }

  Future<void> _selectVariant(String value) async {
    StreamVariant? variant;
    for (final item in _variants) {
      if (item.url == value) {
        variant = item;
        break;
      }
    }
    final target = variant?.url ?? _masterUrl;
    if (target.isEmpty) return;
    if (target == _currentUrl) {
      setState(() => _selectedQuality = variant?.label ?? 'Auto');
      return;
    }
    final position = _player.state.position;
    final duration = _player.state.duration;
    final wasPlaying = _player.state.playing;
    setState(() {
      _currentUrl = target;
      _selectedQuality = variant?.label ?? 'Auto';
      _error = null;
    });
    await _player.open(
      Media(target, httpHeaders: _headers.isEmpty ? null : _headers),
    );
    if (!wasPlaying) await _player.pause();
    if (position > Duration.zero && duration > Duration.zero) {
      await Future<void>.delayed(const Duration(milliseconds: 250));
      await _player.seek(position);
    }
    final subtitle = _selectedSubtitle;
    if (subtitle != null) {
      await _player.setSubtitleTrack(
        SubtitleTrack.uri(
          subtitle.url,
          title: subtitle.label,
          language: subtitle.language,
        ),
      );
    }
  }

  @override
  void dispose() {
    _advanceTimer?.cancel();
    _progressTimer?.cancel();
    if (_metadata.resumable) {
      unawaited(_saveProgress());
      if (!_watchRecorded &&
          _player.state.position > const Duration(seconds: 10)) {
        unawaited(_recordWatchOnce());
      }
    }
    _completedSub?.cancel();
    _errorSub?.cancel();
    _player.dispose();
    super.dispose();
  }

  Map<String, String> _parseHeaders(String raw) {
    if (raw.trim().isEmpty) return const {};
    try {
      final decoded = jsonDecode(raw);
      if (decoded is! List) return const {};
      return {
        for (final item in decoded)
          if (item is Map && item['name'] is String && item['value'] is String)
            item['name'] as String: item['value'] as String,
      };
    } catch (_) {
      return const {};
    }
  }

  Future<void> _prepareNextEpisode() async {
    if (_nextLookup || _nextEpisode != null || !_metadata.resumable) return;
    final season = _metadata.seasonTitle.toLowerCase();
    if (season == 'movie' || season == 'film') return;
    _nextLookup = true;
    try {
      final next = await nextEpisode(
        source: _source,
        seriesTitle: _metadata.seriesTitle,
        seasonTitle: _metadata.seasonTitle,
        sourceSeasonUrl: _metadata.seasonUrl,
        episodeTitle: _metadata.episodeTitle,
        seriesUrl: _metadata.seriesUrl,
        episodeUrl: _metadata.episodeUrl,
        image: _metadata.image,
      ).timeout(const Duration(seconds: 45));
      if (!mounted || next == null) return;
      setState(() => _nextEpisode = next);
    } catch (_) {
      // No next episode is not an error.
    } finally {
      _nextLookup = false;
    }
  }

  Future<void> _playNextEpisode() async {
    final next = _nextEpisode;
    if (next == null) return;
    _progressTimer?.cancel();
    setState(() {
      _players = next.players;
      _attemptIndex = -1;
      _title = next.episodeTitle;
      _metadata = PlaybackMetadata(
        seriesTitle: _metadata.seriesTitle,
        seasonTitle: _metadata.seasonTitle,
        episodeTitle: next.episodeTitle,
        seriesUrl: _metadata.seriesUrl,
        seasonUrl: _metadata.seasonUrl,
        episodeUrl: next.episodeUrl,
        image: _metadata.image,
        genres: _metadata.genres,
      );
      _watchRecorded = false;
      _selectedSubtitle = null;
      _nextEpisode = null;
    });
    await _playSession();
  }

  void _message(String message) {
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(message)));
  }

  bool get _isMovieMetadata {
    final season = _metadata.seasonTitle.toLowerCase();
    return season == 'movie' || season == 'film';
  }

  Future<void> _chooseSubtitle() async {
    if (!_metadata.resumable) {
      _message('Sous-titres indisponibles pour cette lecture.');
      return;
    }
    setState(() => _subtitleBusy = true);
    try {
      var subtitleLanguage = '';
      try {
        final settings = await appSettings().timeout(const Duration(seconds: 5));
        subtitleLanguage = settings.animeLanguage;
      } catch (_) {
        subtitleLanguage = '';
      }
      final options = await findSubtitles(
        seriesTitle: _metadata.seriesTitle,
        seasonTitle: _metadata.seasonTitle,
        episodeTitle: _metadata.episodeTitle,
        isMovie: _isMovieMetadata,
        language: subtitleLanguage,
      ).timeout(const Duration(seconds: 45));
      if (!mounted) return;
      if (options.isEmpty) {
        _message('Aucun sous-titre trouvé pour ce titre.');
        return;
      }
      await showModalBottomSheet<void>(
        context: context,
        backgroundColor: AppColors.surface,
        isScrollControlled: true,
        builder: (sheetContext) {
          return SafeArea(
            child: ConstrainedBox(
              constraints: BoxConstraints(
                maxHeight: MediaQuery.of(sheetContext).size.height * 0.75,
              ),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Padding(
                    padding: const EdgeInsets.fromLTRB(20, 18, 12, 8),
                    child: Row(
                      children: [
                        const Icon(Icons.subtitles_rounded,
                            color: AppColors.accent),
                        const SizedBox(width: 10),
                        Expanded(
                          child: Text(
                            'Sous-titres',
                            style: Theme.of(sheetContext).textTheme.titleLarge,
                          ),
                        ),
                        IconButton(
                          tooltip: 'Fermer',
                          onPressed: () => Navigator.pop(sheetContext),
                          icon: const Icon(Icons.close_rounded),
                        ),
                      ],
                    ),
                  ),
                  ListTile(
                    leading: const Icon(Icons.subtitles_off_rounded),
                    title: const Text('Désactiver les sous-titres'),
                    onTap: () {
                      Navigator.pop(sheetContext);
                      _applySubtitle(null);
                    },
                  ),
                  const Divider(height: 1),
                  Flexible(
                    child: ListView.builder(
                      shrinkWrap: true,
                      itemCount: options.length,
                      itemBuilder: (context, index) {
                        final option = options[index];
                        return ListTile(
                          leading: Icon(
                            option.url.toLowerCase().contains('.srt')
                                ? Icons.description_outlined
                                : Icons.subtitles_outlined,
                          ),
                          title: Text(option.language),
                          subtitle: Text(option.source),
                          onTap: () {
                            Navigator.pop(sheetContext);
                            _applySubtitle(option);
                          },
                        );
                      },
                    ),
                  ),
                ],
              ),
            ),
          );
        },
      );
    } catch (error) {
      if (mounted) _message('Recherche de sous-titres impossible : $error');
    } finally {
      if (mounted) setState(() => _subtitleBusy = false);
    }
  }

  Future<void> _applySubtitle(SubtitleOption? option) async {
    try {
      if (option == null) {
        await _player.setSubtitleTrack(SubtitleTrack.no());
      } else {
        await _player.setSubtitleTrack(
          SubtitleTrack.uri(
            option.url,
            title: option.label,
            language: option.language,
          ),
        );
      }
      if (!mounted) return;
      setState(() => _selectedSubtitle = option);
      _message(option == null
          ? 'Sous-titres désactivés.'
          : 'Sous-titres chargés : ${option.label}');
    } catch (error) {
      if (mounted) _message('Impossible de charger ce sous-titre : $error');
    }
  }

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Scaffold(
      backgroundColor: Colors.black,
      body: SafeArea(
        child: Column(
          children: [
            Container(
              height: 64,
              padding: const EdgeInsets.symmetric(horizontal: 16),
              color: Colors.black,
              child: Row(
                children: [
                  IconButton(
                    tooltip: 'Retour',
                    onPressed: () {
                      if (context.canPop()) {
                        context.pop();
                      } else {
                        context.go('/');
                      }
                    },
                    icon: const Icon(Icons.arrow_back_rounded),
                  ),
                  const SizedBox(width: 4),
                  Expanded(
                    child: Text(
                      _displayTitle,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: textTheme.titleMedium,
                    ),
                  ),
                  if (_metadata.resumable)
                    IconButton(
                      tooltip: 'Sous-titres',
                      onPressed: _subtitleBusy ? null : _chooseSubtitle,
                      icon: _subtitleBusy
                          ? const SizedBox(
                              width: 18,
                              height: 18,
                              child: CircularProgressIndicator(strokeWidth: 2),
                            )
                          : Icon(
                              _selectedSubtitle == null
                                  ? Icons.subtitles_off_rounded
                                  : Icons.subtitles_rounded,
                            ),
                    ),
                  if (_variants.isNotEmpty) ...[
                    PopupMenuButton<String>(
                      tooltip: 'Qualité vidéo',
                      onSelected: _selectVariant,
                      itemBuilder: (context) => [
                        const PopupMenuItem(
                          value: 'auto',
                          child: Text('Auto (adaptatif)'),
                        ),
                        for (final variant in _variants)
                          PopupMenuItem(
                            value: variant.url,
                            child: Text(variant.label),
                          ),
                      ],
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                            horizontal: 10, vertical: 7),
                        decoration: BoxDecoration(
                          color: AppColors.surfaceAlt,
                          borderRadius: BorderRadius.circular(10),
                          border: Border.all(color: AppColors.borderSoft),
                        ),
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            const Icon(Icons.high_quality_rounded,
                                color: AppColors.accent, size: 16),
                            const SizedBox(width: 6),
                            Text(
                              _selectedQuality,
                              style: const TextStyle(
                                fontFamily: 'Inter',
                                fontSize: 11,
                                color: AppColors.text,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                  ],
                  const InfoPill(label: 'media_kit'),
                ],
              ),
            ),
            Expanded(
              child: _trying
                  ? Center(
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          const CircularProgressIndicator(),
                          const SizedBox(height: 16),
                          Text(
                            _status ?? 'Lecture…',
                            style: textTheme.bodyMedium,
                          ),
                        ],
                      ),
                    )
                  : _error != null
                      ? Center(
                          child: Padding(
                            padding: const EdgeInsets.all(24),
                            child: Column(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                const Icon(Icons.error_outline_rounded,
                                    color: AppColors.error, size: 44),
                                const SizedBox(height: 14),
                                Text('Lecture impossible',
                                    style: textTheme.titleLarge),
                                const SizedBox(height: 8),
                                if (_players.isNotEmpty)
                                  Text(
                                    'Lecteur ${_attemptIndex + 1}/${_players.length}',
                                    style: textTheme.labelMedium,
                                  ),
                                const SizedBox(height: 8),
                                ConstrainedBox(
                                  constraints:
                                      const BoxConstraints(maxWidth: 640),
                                  child: Text(
                                    _error!,
                                    textAlign: TextAlign.center,
                                    style: textTheme.bodyMedium
                                        ?.copyWith(color: AppColors.muted),
                                  ),
                                ),
                                const SizedBox(height: 18),
                                Wrap(
                                  spacing: 10,
                                  runSpacing: 10,
                                  alignment: WrapAlignment.center,
                                  children: [
                                    if (_players.isNotEmpty &&
                                        _attemptIndex + 1 <
                                            _players.length)
                                      OutlinedButton.icon(
                                        onPressed: _tryNext,
                                        icon: const Icon(
                                            Icons.skip_next_rounded,
                                            size: 18),
                                        label: const Text('Lecteur suivant'),
                                      ),
                                    FilledButton.icon(
                                      onPressed: _retry,
                                      icon: const Icon(Icons.refresh_rounded,
                                          size: 18),
                                      label: const Text('Réessayer'),
                                    ),
                                  ],
                                ),
                              ],
                            ),
                          ),
                        )
                      : Video(
                          controller: _controller,
                          controls: AdaptiveVideoControls,
                        ),
            ),
            Container(
              color: Colors.black,
              padding: const EdgeInsets.fromLTRB(18, 10, 18, 14),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      const Icon(Icons.hd_rounded,
                          color: AppColors.muted, size: 16),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          'Lecteur intégré · HLS/MP4 · libmpv',
                          style: textTheme.labelMedium,
                        ),
                      ),
                      Text(
                        'Qualité : $_selectedQuality',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: textTheme.labelMedium,
                      ),
                    ],
                  ),
                  if (_nextEpisode != null) ...[
                    const SizedBox(height: 12),
                    FilledButton.icon(
                      onPressed: _playNextEpisode,
                      icon: const Icon(Icons.skip_next_rounded, size: 18),
                      label: Text(
                        'Épisode suivant : ${_nextEpisode!.episodeTitle}',
                      ),
                    ),
                  ],
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
