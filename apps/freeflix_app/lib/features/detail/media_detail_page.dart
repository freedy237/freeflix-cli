import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../design/poster.dart';
import '../../design/tokens.dart';
import '../../core/playback_session.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/downloads.dart';
import '../../src/rust/api/media.dart';
import '../../src/rust/api/state.dart';

class MediaDetailPage extends StatefulWidget {
  const MediaDetailPage({
    super.key,
    required this.source,
    required this.url,
    required this.kind,
    required this.title,
    required this.image,
  });

  final String source;
  final String url;
  final String kind;
  final String title;
  final String image;

  @override
  State<MediaDetailPage> createState() => _MediaDetailPageState();
}

class _MediaDetailPageState extends State<MediaDetailPage> {
  MediaDetail? _detail;
  bool _loading = true;
  String? _error;

  SeasonRef? _selectedSeason;
  SeasonDetail? _season;
  bool _seasonLoading = false;
  String? _seasonError;
  int _languageIndex = 0;
  String? _playerLanguage;
  bool _busy = false;
  bool _following = false;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final detail = await openMedia(source: widget.source, url: widget.url)
          .timeout(const Duration(seconds: 50));
      var following = false;
      try {
        following = await isFollowed(
          provider: widget.source,
          seriesTitle: detail.title,
        ).timeout(const Duration(seconds: 5));
      } catch (_) {
        following = false;
      }
      if (!mounted) return;
      setState(() {
        _detail = detail;
        _following = following;
        _loading = false;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _error = '$error';
      });
    }
  }

  String get _title {
    final detailTitle = _detail?.title ?? '';
    return detailTitle.isNotEmpty ? detailTitle : widget.title;
  }

  String get _kind => _detail?.kind ?? widget.kind;

  String get _image {
    final detailImage = _detail?.image ?? '';
    return detailImage.isNotEmpty ? detailImage : widget.image;
  }

  Future<void> _loadSeason(SeasonRef season) async {
    setState(() {
      _selectedSeason = season;
      _season = null;
      _seasonError = null;
      _seasonLoading = true;
      _languageIndex = 0;
    });
    try {
      final loaded = await openSeason(source: widget.source, url: season.url)
          .timeout(const Duration(seconds: 50));
      if (!mounted) return;
      setState(() {
        _season = loaded;
        _seasonLoading = false;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _seasonLoading = false;
        _seasonError = '$error';
      });
    }
  }

  Future<void> _toggleFollowing() async {
    if (_kind == 'live' || _kind == 'movie') return;
    final next = !_following;
    setState(() => _following = next);
    try {
      await setFollowed(
        provider: widget.source,
        seriesTitle: _title,
        seriesUrl: widget.url,
        seasonUrl: _selectedSeason?.url ?? _season?.url ?? widget.url,
        image: _image,
        followed: next,
      ).timeout(const Duration(seconds: 10));
      if (mounted) {
        _snack(next ? 'Série suivie.' : 'Série retirée des suivis.');
      }
    } catch (error) {
      if (!mounted) return;
      setState(() => _following = !next);
      _snack('Impossible de mettre à jour le suivi : $error');
    }
  }

  Future<void> _openEpisode(EpisodeOption episode) async {
    var players = episode.players;
    if (players.isEmpty) {
      setState(() => _busy = true);
      try {
        players = await episodePlayers(
          source: widget.source,
          url: episode.url,
        ).timeout(const Duration(seconds: 50));
      } catch (error) {
        if (mounted) _snack('Lecteurs indisponibles : $error');
        if (mounted) setState(() => _busy = false);
        return;
      }
      if (mounted) setState(() => _busy = false);
    }
    if (!mounted) return;
    final seasonTitle = _season?.title ?? _selectedSeason?.title ?? 'Saison';
    _showPlayers(
      episode.title,
      players,
      subfolder: seasonTitle,
      metadata: PlaybackMetadata(
        seriesTitle: _detail?.title ?? widget.title,
        seasonTitle: seasonTitle,
        episodeTitle: episode.title,
        seriesUrl: widget.url,
        seasonUrl: _selectedSeason?.url ?? widget.url,
        episodeUrl: episode.url,
        image: _image,
        genres: _detail?.info.genres ?? const [],
      ),
    );
  }

  void _playAny(
    List<PlayOption> players,
    String title, {
    PlaybackMetadata metadata = emptyPlaybackMetadata,
  }) {
    _startPlayback(players, title, 0, metadata: metadata);
  }

  void _startPlayback(
    List<PlayOption> players,
    String title,
    int startIndex, {
    PlaybackMetadata metadata = emptyPlaybackMetadata,
  }) {
    if (players.isEmpty) return;
    final id = PlaybackSessionStore.create(
      source: widget.source,
      title: title,
      players: players,
      startIndex: startIndex,
      metadata: metadata,
    );
    context.push(
      Uri(path: '/player', queryParameters: {'session': id}).toString(),
    );
  }

  void _snack(String message) {
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(message)));
  }

  Future<void> _downloadAny(
    List<PlayOption> players,
    String title,
    String subfolder,
  ) async {
    if (_busy || players.isEmpty) return;
    setState(() => _busy = true);
    StreamResult? stream;
    try {
      for (final player in players) {
        try {
          stream = await resolvePlay(
            source: widget.source,
            option: player,
          );
          break;
        } catch (_) {
          continue;
        }
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
    if (stream == null) {
      if (mounted) _snack('Aucun lecteur de cette source ne répond pour le moment.');
      return;
    }
    if (!mounted) return;

    List<StreamVariant> variants = const [];
    try {
      variants = await streamVariants(
        url: stream.url,
        headers: stream.headers,
      );
    } catch (_) {
      variants = const [];
    }
    if (!mounted) return;

    if (variants.isEmpty) {
      await _startDownload(
        stream,
        title,
        subfolder,
        quality: 'Auto',
      );
      return;
    }
    try {
      final settings = await appSettings().timeout(const Duration(seconds: 5));
      final preferred = int.tryParse(settings.downloadQuality);
      if (preferred != null) {
        for (final variant in variants) {
          if (variant.height == preferred) {
            await _startDownload(
              stream,
              title,
              subfolder,
              quality: variant.label,
              variantUrl: variant.url,
            );
            return;
          }
        }
      }
    } catch (_) {
      // Fall back to the quality chooser.
    }
    if (!mounted) return;
    _showDownloadQuality(stream, variants, title, subfolder);
  }

  void _showDownloadQuality(
    StreamResult stream,
    List<StreamVariant> variants,
    String title,
    String subfolder,
  ) {
    showModalBottomSheet<void>(
      context: context,
      backgroundColor: AppColors.surface,
      showDragHandle: true,
      isScrollControlled: true,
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
                  'Qualité du téléchargement',
                  style: Theme.of(context).textTheme.titleLarge,
                ),
                const SizedBox(height: 6),
                Text(
                  title,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: Theme.of(context)
                      .textTheme
                      .bodyMedium
                      ?.copyWith(color: AppColors.muted),
                ),
                const SizedBox(height: 16),
                for (final option in [
                  (null, 'Auto (meilleure qualité adaptative)'),
                  for (final variant in variants)
                    (variant, variant.label),
                ])
                  Padding(
                    padding: const EdgeInsets.only(bottom: 8),
                    child: OutlinedButton.icon(
                      onPressed: () {
                        Navigator.pop(sheetContext);
                        _startDownload(
                          stream,
                          title,
                          subfolder,
                          quality: option.$1?.label ?? 'Auto',
                          variantUrl: option.$1?.url,
                        );
                      },
                      icon: const Icon(Icons.download_rounded, size: 18),
                      label: Text(option.$2),
                    ),
                  ),
              ],
            ),
          ),
        );
      },
    );
  }

  Future<void> _startDownload(
    StreamResult stream,
    String title,
    String subfolder, {
    required String quality,
    String? variantUrl,
  }) async {
    try {
      await startDownload(
        url: variantUrl ?? stream.url,
        headers: stream.headers,
        title: title,
        subfolder: subfolder,
        quality: quality,
      );
      if (!mounted) return;
      _snack('Téléchargement lancé : $title');
    } catch (error) {
      if (mounted) _snack('Téléchargement impossible : $error');
    }
  }

  String _playerLabel(PlayOption player) {
    return player.language.isEmpty
        ? player.name
        : '${player.name} · ${player.language}';
  }

  void _showPlayers(
    String title,
    List<PlayOption> players, {
    String subfolder = '',
    PlaybackMetadata metadata = emptyPlaybackMetadata,
  }) {
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: AppColors.surface,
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
                Text(title, style: Theme.of(context).textTheme.titleLarge),
                const SizedBox(height: 6),
                Text(
                  'Choisis un lecteur',
                  style: Theme.of(context)
                      .textTheme
                      .bodyMedium
                      ?.copyWith(color: AppColors.muted),
                ),
                const SizedBox(height: 16),
                if (players.isEmpty)
                  const Text('Aucun lecteur disponible pour cet épisode.')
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
                        label: const Text('Lancer la lecture'),
                      ),
                      OutlinedButton.icon(
                        onPressed: () {
                          Navigator.pop(sheetContext);
                          _downloadAny(players, title, subfolder);
                        },
                        icon: const Icon(Icons.download_rounded, size: 18),
                        label: const Text('Télécharger'),
                      ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  Text(
                    'Ou choisis un lecteur précis :',
                    style: Theme.of(context)
                        .textTheme
                        .bodyMedium
                        ?.copyWith(color: AppColors.muted),
                  ),
                  const SizedBox(height: 10),
                  Wrap(
                    spacing: 10,
                    runSpacing: 10,
                    children: [
                      for (var index = 0; index < players.length; index++)
                        OutlinedButton.icon(
                          onPressed: () {
                            Navigator.pop(sheetContext);
                            _startPlayback(players, title, index, metadata: metadata);
                          },
                          icon: const Icon(Icons.play_arrow_rounded, size: 18),
                          label: Text(_playerLabel(players[index])),
                        ),
                    ],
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
      backgroundColor: AppColors.bg,
      appBar: AppBar(
        backgroundColor: AppColors.bg,
        leading: IconButton(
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
        title: Text(_title, maxLines: 1, overflow: TextOverflow.ellipsis),
        actions: [
          if (_detail != null && _kind != 'live' && _kind != 'movie')
            IconButton(
              tooltip: _following ? 'Ne plus suivre' : 'Suivre cette série',
              onPressed: _toggleFollowing,
              icon: Icon(
                _following
                    ? Icons.bookmark_rounded
                    : Icons.bookmark_add_outlined,
                color: _following ? AppColors.accent : null,
              ),
            ),
        ],
      ),
      body: SafeArea(
        child: _loading
            ? const Center(child: CircularProgressIndicator())
            : _error != null
                ? Padding(
                    padding: const EdgeInsets.all(32),
                    child: EmptyState(
                      icon: Icons.cloud_off_rounded,
                      title: 'Fiche indisponible',
                      message: _error!,
                      action: FilledButton.icon(
                        onPressed: _load,
                        icon: const Icon(Icons.refresh_rounded, size: 18),
                        label: const Text('Réessayer'),
                      ),
                    ),
                  )
                : detail == null
                    ? const SizedBox.shrink()
                    : SingleChildScrollView(
                        padding: const EdgeInsets.fromLTRB(32, 8, 32, 48),
                        child: Center(
                          child: ConstrainedBox(
                            constraints: const BoxConstraints(maxWidth: 1080),
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                _DetailHeader(
                                  title: _title,
                                  image: _image,
                                  source: widget.source,
                                  kind: _kind,
                                ),
                                const SizedBox(height: 24),
                                _MediaOverview(info: detail.info),
                                if (_busy) ...[
                                  const SizedBox(height: 18),
                                  const LinearProgressIndicator(
                                    color: AppColors.accent,
                                    backgroundColor: AppColors.surfaceAlt,
                                  ),
                                ],
                                const SizedBox(height: 30),
                                if (detail.kind == 'series' ||
                                    detail.kind == 'anime' ||
                                    detail.seasons.isNotEmpty)
                                  _buildSeries(detail)
                                else
                                  _buildPlayers(detail),
                              ],
                            ),
                          ),
                        ),
                      ),
      ),
    );
  }

  Widget _buildPlayers(MediaDetail detail) {
    if (detail.players.isEmpty) {
      return const EmptyState(
        icon: Icons.tv_off_rounded,
        title: 'Aucun lecteur trouvé',
        message: 'Cette source ne propose pas de flux lisible pour ce titre.',
      );
    }
    final languages = <String>{
      for (final player in detail.players)
        if (player.language.isNotEmpty) player.language,
    }.toList()
      ..sort();
    final selectedLanguage = _playerLanguage != null &&
            languages.contains(_playerLanguage)
        ? _playerLanguage
        : null;
    final players = selectedLanguage == null
        ? detail.players
        : detail.players
            .where((player) => player.language == selectedLanguage)
            .toList();
    final metadata = detail.kind == 'live'
        ? emptyPlaybackMetadata
        : PlaybackMetadata(
            seriesTitle: _title,
            seasonTitle: 'Movie',
            episodeTitle: _title,
            seriesUrl: widget.url,
            seasonUrl: widget.url,
            episodeUrl: widget.url,
            image: _image,
            genres: _detail?.info.genres ?? const [],
          );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const SectionHeader(title: 'Lecteurs', subtitle: 'Choisis ta source'),
        if (languages.length > 1) ...[
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              ChoiceChip(
                label: const Text('Toutes'),
                selected: selectedLanguage == null,
                onSelected: (_) => setState(() => _playerLanguage = null),
                avatar: const Icon(Icons.language_rounded, size: 16),
              ),
              for (final language in languages)
                ChoiceChip(
                  label: Text(language),
                  selected: selectedLanguage == language,
                  onSelected: (_) => setState(() => _playerLanguage = language),
                ),
            ],
          ),
          const SizedBox(height: 16),
        ],
        Wrap(
          spacing: 10,
          runSpacing: 10,
          children: [
            FilledButton.icon(
              onPressed: _busy ? null : () => _playAny(players, _title, metadata: metadata),
              icon: const Icon(Icons.play_arrow_rounded, size: 20),
              label: const Text('Lancer la lecture'),
            ),
            if (detail.kind != 'live')
              OutlinedButton.icon(
                onPressed:
                    _busy ? null : () => _downloadAny(players, _title, ''),
                icon: const Icon(Icons.download_rounded, size: 18),
                label: const Text('Télécharger'),
              ),
          ],
        ),
        const SizedBox(height: 18),
        Text(
          'Ou choisis un lecteur précis :',
          style: Theme.of(context)
              .textTheme
              .bodyMedium
              ?.copyWith(color: AppColors.muted),
        ),
        const SizedBox(height: 10),
        Wrap(
          spacing: 10,
          runSpacing: 10,
          children: [
            for (var index = 0; index < players.length; index++)
              OutlinedButton.icon(
                onPressed: _busy
                    ? null
                    : () => _startPlayback(players, _title, index, metadata: metadata),
                icon: const Icon(Icons.play_arrow_rounded, size: 18),
                label: Text(_playerLabel(players[index])),
              ),
          ],
        ),
        const SizedBox(height: 12),
        Text(
          'Certains lecteurs peuvent être momentanément indisponibles : essaie-en un autre.',
          style: Theme.of(context)
              .textTheme
              .bodyMedium
              ?.copyWith(color: AppColors.muted),
        ),
      ],
    );
  }

  Widget _buildSeries(MediaDetail detail) {
    if (_season != null) return _buildSeason(detail);
    if (_seasonLoading) {
      return const Padding(
        padding: EdgeInsets.all(28),
        child: Center(child: CircularProgressIndicator()),
      );
    }
    if (_seasonError != null) {
      return Column(
        children: [
          EmptyState(
            icon: Icons.cloud_off_rounded,
            title: 'Saison indisponible',
            message: _seasonError!,
          ),
          const SizedBox(height: 12),
          Wrap(
            spacing: 10,
            runSpacing: 10,
            children: [
              OutlinedButton.icon(
                onPressed: () {
                  final season = _selectedSeason;
                  if (season != null) _loadSeason(season);
                },
                icon: const Icon(Icons.refresh_rounded, size: 18),
                label: const Text('Réessayer'),
              ),
              TextButton.icon(
                onPressed: () => setState(() {
                  _season = null;
                  _selectedSeason = null;
                  _seasonError = null;
                }),
                icon: const Icon(Icons.arrow_back_rounded, size: 18),
                label: const Text('Toutes les saisons'),
              ),
            ],
          ),
        ],
      );
    }
    if (detail.seasons.isEmpty) {
      return const EmptyState(
        icon: Icons.tv_off_rounded,
        title: 'Aucune saison',
        message: 'Cette série ne contient pas de saison accessible.',
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const SectionHeader(title: 'Saisons', subtitle: 'Choisis une saison'),
        for (final season in detail.seasons)
          Padding(
            padding: const EdgeInsets.only(bottom: 10),
            child: Material(
              color: AppColors.surface,
              borderRadius: BorderRadius.circular(16),
              child: InkWell(
                borderRadius: BorderRadius.circular(16),
                onTap: _busy ? null : () => _loadSeason(season),
                child: Container(
                  padding:
                      const EdgeInsets.symmetric(horizontal: 18, vertical: 16),
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(16),
                    border: Border.all(color: AppColors.borderSoft),
                  ),
                  child: Row(
                    children: [
                      const Icon(Icons.video_library_outlined,
                          color: AppColors.accent, size: 20),
                      const SizedBox(width: 12),
                      Expanded(
                        child: Text(
                          season.title,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: Theme.of(context).textTheme.titleMedium,
                        ),
                      ),
                      const Icon(Icons.chevron_right_rounded,
                          color: AppColors.muted),
                    ],
                  ),
                ),
              ),
            ),
          ),
      ],
    );
  }

  Widget _buildSeason(MediaDetail detail) {
    final season = _season!;
    final groups = season.groups;
    final groupIndex = groups.isEmpty ? 0 : _languageIndex.clamp(0, groups.length - 1);
    final group = groups.isEmpty ? null : groups[groupIndex];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            if (detail.seasons.length > 1)
              IconButton(
                tooltip: 'Toutes les saisons',
                onPressed: _busy
                    ? null
                    : () => setState(() {
                          _season = null;
                          _selectedSeason = null;
                        }),
                icon: const Icon(Icons.arrow_back_rounded),
              ),
            Expanded(
              child: Text(
                season.title,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: Theme.of(context).textTheme.titleLarge,
              ),
            ),
          ],
        ),
        if (groups.length > 1) ...[
          const SizedBox(height: 12),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (var index = 0; index < groups.length; index++)
                ChoiceChip(
                  label: Text(_languageLabel(groups[index].language)),
                  selected: index == groupIndex,
                  onSelected: (_) => setState(() => _languageIndex = index),
                ),
            ],
          ),
        ],
        const SizedBox(height: 18),
        if (group == null || group.episodes.isEmpty)
          const Text('Aucun épisode trouvé pour cette saison.')
        else
          for (final episode in group.episodes)
            Padding(
              padding: const EdgeInsets.only(bottom: 8),
              child: Material(
                color: AppColors.surface,
                borderRadius: BorderRadius.circular(14),
                child: InkWell(
                  borderRadius: BorderRadius.circular(14),
                  onTap: _busy ? null : () => _openEpisode(episode),
                  child: Container(
                    padding:
                        const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
                    decoration: BoxDecoration(
                      borderRadius: BorderRadius.circular(14),
                      border: Border.all(color: AppColors.borderSoft),
                    ),
                    child: Row(
                      children: [
                        const Icon(Icons.play_circle_outline_rounded,
                            color: AppColors.accent, size: 22),
                        const SizedBox(width: 12),
                        Expanded(
                          child: Text(
                            episode.title,
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                            style: Theme.of(context).textTheme.bodyLarge,
                          ),
                        ),
                        const Icon(Icons.chevron_right_rounded,
                            color: AppColors.muted),
                      ],
                    ),
                  ),
                ),
              ),
            ),
      ],
    );
  }
}

String _languageLabel(String language) {
  return switch (language.toLowerCase()) {
    'default' => 'Par défaut',
    'vostfr' => 'VOSTFR',
    'vf' => 'VF',
    _ => language,
  };
}

class _MediaOverview extends StatelessWidget {
  const _MediaOverview({required this.info});

  final MediaInfo info;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final facts = <Widget>[
      if (info.year.isNotEmpty) InfoPill(label: info.year),
      if (info.runtime.isNotEmpty) InfoPill(label: info.runtime),
      if (info.rating.isNotEmpty) InfoPill(label: 'Note ${info.rating}'),
      if (info.status.isNotEmpty) InfoPill(label: info.status),
      if (info.quality.isNotEmpty) InfoPill(label: info.quality),
    ];
    final hasContent = info.synopsis.isNotEmpty ||
        info.genres.isNotEmpty ||
        info.cast.isNotEmpty ||
        info.directors.isNotEmpty ||
        info.originalTitle.isNotEmpty ||
        facts.isNotEmpty;
    if (!hasContent) {
      return const SizedBox.shrink();
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (info.synopsis.isNotEmpty) ...[
          Text('Synopsis', style: textTheme.titleLarge),
          const SizedBox(height: 10),
          Text(info.synopsis, style: textTheme.bodyLarge?.copyWith(height: 1.6)),
          const SizedBox(height: 22),
        ],
        if (facts.isNotEmpty) ...[
          Wrap(spacing: 8, runSpacing: 8, children: facts),
          const SizedBox(height: 18),
        ],
        if (info.genres.isNotEmpty) ...[
          Text('Genres', style: textTheme.titleMedium),
          const SizedBox(height: 8),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final genre in info.genres) InfoPill(label: genre),
            ],
          ),
          const SizedBox(height: 18),
        ],
        if (info.originalTitle.isNotEmpty) ...[
          Text(
            'Titre original : ${info.originalTitle}',
            style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
          ),
          const SizedBox(height: 10),
        ],
        if (info.directors.isNotEmpty) ...[
          Text(
            'Réalisation : ${info.directors.join(', ')}',
            style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
          ),
          const SizedBox(height: 8),
        ],
        if (info.cast.isNotEmpty) ...[
          Text(
            'Avec : ${info.cast.join(', ')}',
            style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
          ),
          const SizedBox(height: 8),
        ],
        if (info.languages.isNotEmpty) ...[
          Text(
            'Langues : ${info.languages.join(', ')}',
            style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
          ),
          const SizedBox(height: 8),
        ],
        if (info.trailerUrl.isNotEmpty) ...[
          SelectableText(
            'Bande-annonce : ${info.trailerUrl}',
            style: textTheme.labelMedium?.copyWith(color: AppColors.info),
          ),
          const SizedBox(height: 8),
        ],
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
  });

  final String title;
  final String image;
  final String source;
  final String kind;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final poster = ClipRRect(
      borderRadius: BorderRadius.circular(18),
      child: SizedBox(
        width: 170,
        height: 255,
        child: PosterImage(
          image: image,
          icon: kind == 'series' || kind == 'anime'
              ? Icons.tv_rounded
              : Icons.movie_rounded,
        ),
      ),
    );
    final copy = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            InfoPill(label: source),
            InfoPill(label: _kindLabel(kind)),
          ],
        ),
        const SizedBox(height: 14),
        Text(title, style: textTheme.headlineSmall),
        if (kind == 'live') ...[
          const SizedBox(height: 10),
          Text(
            'Choisis un flux live pour lancer la lecture.',
            style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
          ),
        ],
      ],
    );
    return LayoutBuilder(
      builder: (context, constraints) {
        if (constraints.maxWidth < 620) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [poster, const SizedBox(height: 20), copy],
          );
        }
        return Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            poster,
            const SizedBox(width: 28),
            Expanded(child: copy),
          ],
        );
      },
    );
  }
}

String _kindLabel(String kind) => switch (kind) {
      'movie' => 'Film',
      'series' => 'Série',
      'anime' => 'Anime',
      'live' => 'Live TV',
      _ => kind,
    };
