import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../design/brand_mark.dart';
import '../../design/poster.dart';
import '../../design/tokens.dart';
import '../../core/history_actions.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/anilist.dart' as anilist;
import '../../src/rust/api/media.dart';
import '../../src/rust/api/state.dart';

String _heroImageUrl(String image) {
  // TMDB serves the same poster at multiple widths. Use a sharper file for
  // the hero backdrop instead of stretching the w500 thumbnail.
  return image.replaceFirst(
    RegExp(r'image\.tmdb\.org/t/p/(w\d+|original)/'),
    'image.tmdb.org/t/p/w780/',
  );
}

class HomePage extends StatefulWidget {
  const HomePage({super.key});

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  HomeFeed? _feed;
  List<HistoryEntry> _history = const [];
  List<anilist.AniListContinueEntry> _anilistContinue = const [];
  List<anilist.AniListMediaItem> _anilistTrending = const [];
  bool _loading = true;
  String? _error;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<List<HistoryEntry>> _loadHistory() async {
    try {
      return await continueWatching(limit: 12)
          .timeout(const Duration(seconds: 8));
    } catch (_) {
      return const [];
    }
  }

  Future<void> _load() async {
    if (mounted) {
      setState(() {
        _loading = true;
        _error = null;
      });
    }
    try {
      final historyFuture = _loadHistory();
      final feed = await homeFeed().timeout(const Duration(seconds: 50));
      final history = await historyFuture;
      if (!mounted) return;
      setState(() {
        _feed = feed;
        _history = history;
        _loading = false;
      });
      // AniList is an optional network rail: load it after the home feed so
      // a slow/expired AniList token can never delay the catalogue.
      unawaited(_loadAniList());
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _error = '$error';
      });
    }
  }

  Future<void> _loadAniList() async {
    final continueFuture = anilist
        .anilistContinue()
        .timeout(const Duration(seconds: 12));
    final trendingFuture = anilist
        .anilistTrending(limit: 12)
        .timeout(const Duration(seconds: 12));
    List<anilist.AniListContinueEntry> continueEntries = const [];
    List<anilist.AniListMediaItem> trending = const [];
    try {
      continueEntries = await continueFuture;
    } catch (_) {
      // No token, invalid token or network outage: hide the rail.
    }
    try {
      trending = await trendingFuture;
    } catch (_) {
      // Public trending is optional.
    }
    if (!mounted) return;
    setState(() {
      _anilistContinue = continueEntries;
      _anilistTrending = trending;
    });
  }

  Future<void> _resumeHistory(HistoryEntry entry) async {
    await resumeHistoryEntry(context, entry);
    if (mounted) unawaited(_load());
  }

  void _openAniList(_AniListItem item) {
    context.push(
      Uri(
        path: '/detail',
        queryParameters: {
          'source': 'GoldenAnime',
          'url': 'anilist:${item.id}',
          'kind': 'anime',
          'title': item.title,
          'image': item.image,
        },
      ).toString(),
    );
  }

  String _anilistProgress(anilist.AniListContinueEntry entry) {
    if (entry.episodes > 0 && entry.progress >= entry.episodes) {
      return 'Terminé · ${entry.progress}/${entry.episodes}';
    }
    final next = entry.nextEpisode > 0
        ? entry.nextEpisode
        : entry.progress + 1;
    return entry.episodes > 0
        ? 'Épisode $next/${entry.episodes}'
        : 'Épisode $next';
  }

  MediaCard? _heroCard() {
    final sections = _feed?.sections ?? const <HomeSection>[];
    for (final kind in ['movie', 'series', 'live']) {
      for (final section in sections) {
        for (final card in section.items) {
          if (card.kind == kind && card.image.isNotEmpty) return card;
        }
      }
    }
    for (final section in sections) {
      for (final card in section.items) {
        if (card.kind == 'movie' || card.kind == 'series') return card;
      }
    }
    return null;
  }

  @override
  Widget build(BuildContext context) {
    final feed = _feed;
    return SafeArea(
      child: RefreshIndicator(
        color: AppColors.accent,
        backgroundColor: AppColors.surface,
        onRefresh: _load,
        child: SingleChildScrollView(
          physics: const AlwaysScrollableScrollPhysics(),
          padding: const EdgeInsets.fromLTRB(32, 30, 32, 48),
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 1180),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  PageHeader(
                    title: 'Bonjour',
                    subtitle: 'Votre coin cinéma',
                    trailing: TextButton.icon(
                      onPressed: () => context.go('/search'),
                      icon: const Icon(Icons.search_rounded, size: 18),
                      label: const Text('Rechercher'),
                    ),
                  ),
                  if (_loading)
                    const _HomeLoading()
                  else if (_error != null)
                    EmptyState(
                      icon: Icons.cloud_off_rounded,
                      title: 'Le catalogue n’a pas répondu',
                      message: _error!,
                      action: FilledButton.icon(
                        onPressed: _load,
                        icon: const Icon(Icons.refresh_rounded, size: 18),
                        label: const Text('Réessayer'),
                      ),
                    )
                  else if (feed == null || feed.sections.isEmpty)
                    const EmptyState(
                      icon: Icons.movie_filter_rounded,
                      title: 'Rien à afficher pour le moment',
                      message:
                          'Les sources sont peut-être momentanément indisponibles. Réessaie dans un instant.',
                    )
                  else ...[
                    _Hero(
                      card: _heroCard(),
                      onPlay: () {
                        final card = _heroCard();
                        if (card != null) _openDetail(context, card);
                      },
                      onSearch: () => context.go('/search'),
                    ),
                    const SizedBox(height: 38),
                    if (_history.isNotEmpty) ...[
                      SectionHeader(
                        title: 'Continuer à regarder',
                        subtitle: '${_history.length} titres',
                      ),
                      _HistoryRail(
                        history: _history,
                        onTap: _resumeHistory,
                      ),
                      const SizedBox(height: 34),
                    ],
                    if (_anilistContinue.isNotEmpty) ...[
                      SectionHeader(
                        title: 'Continuer depuis AniList',
                        subtitle: '${_anilistContinue.length} animes',
                      ),
                      _AniListRail(
                        items: [
                          for (final entry in _anilistContinue)
                            _AniListItem(
                              id: entry.mediaId.toString(),
                              title: entry.title,
                              image: entry.image,
                              subtitle: _anilistProgress(entry),
                            ),
                        ],
                        onTap: _openAniList,
                      ),
                      const SizedBox(height: 34),
                    ],
                    for (final section in feed.sections) ...[
                      _Rail(section: section),
                      const SizedBox(height: 34),
                    ],
                    if (_anilistTrending.isNotEmpty) ...[
                      SectionHeader(
                        title: 'Tendances AniList',
                        subtitle: '${_anilistTrending.length} animes',
                      ),
                      _AniListRail(
                        items: [
                          for (final media in _anilistTrending)
                            _AniListItem(
                              id: media.id.toString(),
                              title: media.title,
                              image: media.image,
                              subtitle: [
                                if (media.format.isNotEmpty) media.format,
                                if (media.year.isNotEmpty) media.year,
                                if (media.rating.isNotEmpty)
                                  '★ ${media.rating}',
                              ].join(' · '),
                            ),
                        ],
                        onTap: _openAniList,
                      ),
                      const SizedBox(height: 34),
                    ],
                    _TuiNotice(),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

void _openDetail(BuildContext context, MediaCard card) {
  context.push(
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
  );
}

String _kindLabel(String kind) => switch (kind) {
      'movie' => 'Film',
      'series' => 'Série',
      'anime' => 'Anime',
      'live' => 'Live',
      _ => kind,
    };

class _HistoryRail extends StatelessWidget {
  const _HistoryRail({required this.history, required this.onTap});

  final List<HistoryEntry> history;
  final Future<void> Function(HistoryEntry entry) onTap;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      height: 286,
      child: ListView.separated(
        scrollDirection: Axis.horizontal,
        itemCount: history.length,
        separatorBuilder: (context, index) => const SizedBox(width: 14),
        itemBuilder: (context, index) {
          final entry = history[index];
          return _HistoryCard(entry: entry, onTap: () => onTap(entry));
        },
      ),
    );
  }
}

class _HistoryCard extends StatelessWidget {
  const _HistoryCard({required this.entry, required this.onTap});

  final HistoryEntry entry;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final progress = entry.duration > 0
        ? (entry.position / entry.duration).clamp(0.0, 1.0)
        : 0.0;
    final episode = entry.episodeTitle.isEmpty ? '' : entry.episodeTitle;
    final subtitle = entry.seasonTitle == 'Movie' || entry.seasonTitle == 'Film'
        ? 'Film'
        : episode.isEmpty
            ? entry.seasonTitle
            : '${entry.seasonTitle} · $episode';
    return SizedBox(
      width: 154,
      child: InkWell(
        borderRadius: BorderRadius.circular(16),
        onTap: onTap,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            ClipRRect(
              borderRadius: BorderRadius.circular(16),
              child: AspectRatio(
                aspectRatio: 2 / 3,
                child: Stack(
                  fit: StackFit.expand,
                  children: [
                    PosterImage(
                      image: entry.image,
                      icon: Icons.play_circle_outline_rounded,
                    ),
                    if (progress > 0)
                      Positioned(
                        left: 0,
                        right: 0,
                        bottom: 0,
                        child: LinearProgressIndicator(
                          value: progress,
                          minHeight: 4,
                          color: AppColors.accent,
                          backgroundColor: Colors.black.withValues(alpha: 0.55),
                        ),
                      ),
                    if (entry.watched)
                      const Positioned(
                        right: 8,
                        top: 8,
                        child: Icon(Icons.check_circle_rounded,
                            color: AppColors.success, size: 18),
                      ),
                  ],
                ),
              ),
            ),
            const SizedBox(height: 9),
            Text(
              entry.seriesTitle,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: textTheme.titleSmall,
            ),
            const SizedBox(height: 3),
            Text(
              subtitle,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: textTheme.labelMedium,
            ),
          ],
        ),
      ),
    );
  }
}

class _HomeLoading extends StatelessWidget {
  const _HomeLoading();

  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(28),
      decoration: BoxDecoration(
        color: AppColors.surface,
        borderRadius: BorderRadius.circular(22),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: Column(
        children: [
          const LinearProgressIndicator(
            color: AppColors.accent,
            backgroundColor: AppColors.surfaceAlt,
          ),
          const SizedBox(height: 18),
          Text(
            'Chargement des films, séries et du live…',
            style: Theme.of(context)
                .textTheme
                .bodyMedium
                ?.copyWith(color: AppColors.muted),
          ),
        ],
      ),
    );
  }
}

class _Hero extends StatelessWidget {
  const _Hero({
    required this.card,
    required this.onPlay,
    required this.onSearch,
  });

  final MediaCard? card;
  final VoidCallback onPlay;
  final VoidCallback onSearch;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final card = this.card;
    final title = card?.title ?? 'Tout le streaming,\nsans abonnement.';
    final subtitle = card == null
        ? 'Films, séries et live TV réunis dans une interface lisible.'
        : '${_kindLabel(card.kind)} · ${card.source}';
    return SizedBox(
      height: 440,
      width: double.infinity,
      child: ClipRRect(
        borderRadius: BorderRadius.circular(28),
        child: Stack(
          fit: StackFit.expand,
          children: [
            if (card != null && card.image.isNotEmpty)
              Image.network(
                _heroImageUrl(card.image),
                fit: BoxFit.cover,
                gaplessPlayback: true,
                filterQuality: FilterQuality.medium,
                errorBuilder: (context, error, stackTrace) => const SizedBox(),
              ),
            const DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.centerLeft,
                  end: Alignment.centerRight,
                  colors: [
                    Color(0xF20B0B0F),
                    Color(0x990B0B0F),
                    Color(0x22000000),
                  ],
                ),
              ),
            ),
            const DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  colors: [
                    Color(0x22000000),
                    Color(0x550B0B0F),
                    Color(0xDD0B0B0F),
                  ],
                ),
              ),
            ),
            Positioned(
              right: -40,
              top: -80,
              child: Container(
                width: 320,
                height: 320,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  gradient: RadialGradient(
                    colors: [
                      AppColors.brandViolet.withValues(alpha: 0.20),
                      Colors.transparent,
                    ],
                  ),
                ),
              ),
            ),
            Positioned(
              left: 34,
              right: 34,
              bottom: 32,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  const Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      InfoPill(label: 'Gratuit'),
                      InfoPill(label: 'Sans pub'),
                      InfoPill(label: 'Sans compte'),
                    ],
                  ),
                  const SizedBox(height: 18),
                  ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 760),
                    child: Text(
                      title,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: textTheme.displayMedium,
                    ),
                  ),
                  const SizedBox(height: 10),
                  Text(
                    subtitle,
                    style: textTheme.bodyLarge?.copyWith(color: AppColors.muted),
                  ),
                  const SizedBox(height: 22),
                  Wrap(
                    spacing: 12,
                    runSpacing: 12,
                    children: [
                      if (card != null)
                        FilledButton.icon(
                          onPressed: onPlay,
                          icon: const Icon(Icons.play_arrow_rounded, size: 22),
                          label: const Text('Regarder'),
                        ),
                      OutlinedButton.icon(
                        onPressed: onSearch,
                        icon: const Icon(Icons.explore_rounded, size: 18),
                        label: const Text('Explorer'),
                      ),
                    ],
                  ),
                ],
              ),
            ),
            if (card == null)
              const Positioned(
                right: 40,
                top: 34,
                child: BrandMark(size: 86),
              ),
          ],
        ),
      ),
    );
  }
}

class _Rail extends StatelessWidget {
  const _Rail({required this.section});

  final HomeSection section;

  @override
  Widget build(BuildContext context) {
    final live = section.title == 'Live TV';
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        SectionHeader(
          title: section.title,
          subtitle: '${section.items.length} titres',
        ),
        SizedBox(
          height: live ? 240 : 286,
          child: ListView.separated(
            scrollDirection: Axis.horizontal,
            itemCount: section.items.length,
            separatorBuilder: (context, index) => const SizedBox(width: 14),
            itemBuilder: (context, index) {
              final card = section.items[index];
              return live
                  ? _LiveCard(card: card)
                  : _CatalogCard(card: card);
            },
          ),
        ),
      ],
    );
  }
}

class _CatalogCard extends StatelessWidget {
  const _CatalogCard({required this.card});

  final MediaCard card;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return SizedBox(
      width: 154,
      child: InkWell(
        borderRadius: BorderRadius.circular(16),
        onTap: () => _openDetail(context, card),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            ClipRRect(
              borderRadius: BorderRadius.circular(16),
              child: AspectRatio(
                aspectRatio: 2 / 3,
                child: Stack(
                  fit: StackFit.expand,
                  children: [
                    PosterImage(
                      image: card.image,
                      icon: card.kind == 'series' || card.kind == 'anime'
                          ? Icons.tv_rounded
                          : Icons.movie_rounded,
                    ),
                    Positioned(
                      left: 8,
                      top: 8,
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                            horizontal: 8, vertical: 4),
                        decoration: BoxDecoration(
                          color: Colors.black.withValues(alpha: 0.72),
                          borderRadius: BorderRadius.circular(8),
                        ),
                        child: Text(
                          _kindLabel(card.kind),
                          style: const TextStyle(
                            fontFamily: 'Inter',
                            fontSize: 10,
                            fontWeight: FontWeight.w700,
                            color: AppColors.text,
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
            const SizedBox(height: 9),
            Text(
              card.title,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: textTheme.titleSmall,
            ),
            const SizedBox(height: 3),
            Text(
              card.subtitle,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: textTheme.labelMedium,
            ),
          ],
        ),
      ),
    );
  }
}

class _LiveCard extends StatelessWidget {
  const _LiveCard({required this.card});

  final MediaCard card;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final isLive = card.subtitle.startsWith('EN DIRECT');
    return SizedBox(
      width: 270,
      child: InkWell(
        borderRadius: BorderRadius.circular(18),
        onTap: () => _openDetail(context, card),
        child: Container(
          padding: const EdgeInsets.all(18),
          decoration: BoxDecoration(
            gradient: const LinearGradient(
              begin: Alignment.topLeft,
              end: Alignment.bottomRight,
              colors: [Color(0xFF241C2E), AppColors.surface],
            ),
            borderRadius: BorderRadius.circular(18),
            border: Border.all(color: AppColors.borderSoft),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Container(
                    padding:
                        const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
                    decoration: BoxDecoration(
                      color: (isLive ? AppColors.error : AppColors.warning)
                          .withValues(alpha: 0.18),
                      borderRadius: BorderRadius.circular(99),
                    ),
                    child: Text(
                      isLive ? 'EN DIRECT' : 'À VENIR',
                      style: TextStyle(
                        fontFamily: 'Inter',
                        fontSize: 10,
                        fontWeight: FontWeight.w800,
                        letterSpacing: 0.8,
                        color: isLive ? AppColors.error : AppColors.warning,
                      ),
                    ),
                  ),
                  const Spacer(),
                  const Icon(Icons.sports_soccer_rounded,
                      color: AppColors.accent, size: 20),
                ],
              ),
              const Spacer(),
              if (card.image.isNotEmpty)
                SizedBox(
                  width: 52,
                  height: 52,
                  child: ClipOval(
                    child: Image.network(
                      card.image,
                      fit: BoxFit.cover,
                      errorBuilder: (context, error, stackTrace) =>
                          const Icon(Icons.sports_soccer_rounded,
                              color: AppColors.border, size: 36),
                    ),
                  ),
                ),
              const SizedBox(height: 10),
              Text(
                card.title,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: textTheme.titleSmall,
              ),
              const SizedBox(height: 4),
              Text(
                card.subtitle,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: textTheme.labelMedium,
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _TuiNotice extends StatelessWidget {
  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(18),
      decoration: BoxDecoration(
        color: AppColors.surface,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: Row(
        children: [
          const Icon(Icons.terminal_rounded, color: AppColors.info, size: 18),
          const SizedBox(width: 10),
          Expanded(
            child: Text(
              'FreeFlix CLI reste disponible pour le terminal : mêmes sources, mêmes lecteurs, avec sixel et chafa.',
              style: Theme.of(context)
                  .textTheme
                  .bodyMedium
                  ?.copyWith(color: AppColors.muted),
            ),
          ),
        ],
      ),
    );
  }
}


class _AniListItem {
  const _AniListItem({
    required this.id,
    required this.title,
    required this.image,
    required this.subtitle,
  });

  final String id;
  final String title;
  final String image;
  final String subtitle;
}

class _AniListRail extends StatelessWidget {
  const _AniListRail({required this.items, required this.onTap});

  final List<_AniListItem> items;
  final void Function(_AniListItem item) onTap;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      height: 286,
      child: ListView.separated(
        scrollDirection: Axis.horizontal,
        itemCount: items.length,
        separatorBuilder: (context, index) => const SizedBox(width: 14),
        itemBuilder: (context, index) {
          final item = items[index];
          return SizedBox(
            width: 154,
            child: InkWell(
              borderRadius: BorderRadius.circular(16),
              onTap: () => onTap(item),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  ClipRRect(
                    borderRadius: BorderRadius.circular(16),
                    child: AspectRatio(
                      aspectRatio: 2 / 3,
                      child: PosterImage(
                        image: item.image,
                        icon: Icons.auto_awesome_rounded,
                      ),
                    ),
                  ),
                  const SizedBox(height: 9),
                  Text(
                    item.title,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: Theme.of(context).textTheme.titleSmall,
                  ),
                  const SizedBox(height: 3),
                  Text(
                    item.subtitle,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: Theme.of(context).textTheme.labelMedium,
                  ),
                ],
              ),
            ),
          );
        },
      ),
    );
  }
}
