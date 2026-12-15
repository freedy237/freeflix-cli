import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../design/brand_mark.dart';
import '../../design/poster.dart';
import '../../design/tokens.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/media.dart';

class HomePage extends StatefulWidget {
  const HomePage({super.key});

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  HomeFeed? _feed;
  bool _loading = true;
  String? _error;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    if (mounted) {
      setState(() {
        _loading = true;
        _error = null;
      });
    }
    try {
      final feed = await homeFeed().timeout(const Duration(seconds: 50));
      if (!mounted) return;
      setState(() {
        _feed = feed;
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
                    for (final section in feed.sections) ...[
                      _Rail(section: section),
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
                card.image,
                fit: BoxFit.cover,
                gaplessPlayback: true,
                errorBuilder: (context, error, stackTrace) => const SizedBox(),
              ),
            const DecoratedBox(
              decoration: BoxDecoration(gradient: AppGradients.hero),
            ),
            const DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  colors: [
                    Color(0x22000000),
                    Color(0x660B0B0F),
                    Color(0xEE0B0B0F),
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
