import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../design/smooth_scroll.dart';
import '../../core/anilist_link.dart';
import '../../core/i18n.dart';
import '../../core/prefs.dart';
import '../../core/shown.dart';
import '../../core/watching.dart';
import '../../core/error_text.dart';
import '../../design/brand_mark.dart';
import '../../design/ambient.dart';
import '../../design/rail.dart';
import '../../design/tokens.dart';
import '../../core/history_actions.dart';
import '../../core/poster_provider.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/for_you.dart';
import '../../src/rust/api/anilist.dart' as anilist;
import '../../src/rust/api/media.dart';
import '../../src/rust/api/schedule.dart';
import '../../src/rust/api/state.dart';

String _heroImageUrl(String image) {
  // TMDB serves the same poster at multiple widths. Use a sharper file for
  // the hero backdrop instead of stretching the w500 thumbnail.
  return image.replaceFirst(
    RegExp(r'image\.tmdb\.org/t/p/(w\d+|original)/'),
    'image.tmdb.org/t/p/w780/',
  );
}

/// Decoded no larger than the screen: some posters are published very large.
ImageProvider _heroImage(BuildContext context, String url) => ResizeImage(
  PosterProvider(url),
  width:
      (MediaQuery.sizeOf(context).width *
              MediaQuery.devicePixelRatioOf(context))
          .round()
          .clamp(480, 1280),
);

const _homeParts = ['catalogue', 'anime', 'anime_vo', 'live'];
const _railOrder = [
  'Films du moment',
  'Nouveaux films',
  'Nouvelles séries',
  'Pour toi',
  'Animes pour toi',
  'Films',
  'Séries',
  'Animes',
  'Animes VO',
  'Live TV',
];

/// Titles of the last home page, to suggest something elsewhere.
List<HomeSection> get suggestedSections => [
  for (final section in _sessionFeed?.sections ?? const <HomeSection>[])
    if (section.title != 'Live TV') section,
];

class HomePage extends StatefulWidget {
  const HomePage({super.key});

  @override
  State<HomePage> createState() => _HomePageState();
}

/// Catalogue kept while the app runs: coming back to the home tab must not
/// reload everything.
HomeFeed? _sessionFeed;
DateTime? _sessionFeedAt;
String _sessionFeedLanguage = '';
const _feedLifetime = Duration(minutes: 15);

class _HomePageState extends State<HomePage> with ShownAware {
  final String _language = contentLanguage.value;
  late HomeFeed? _feed = _sessionFeedLanguage == _language
      ? _sessionFeed
      : null;
  List<HistoryEntry> _history = const [];
  Map<String, SportMatch> _matchDetails = const {};
  bool _loadingMatchDetails = false;
  DateTime? _matchesAsked;
  List<anilist.AniListContinueEntry> _anilistContinue = const [];
  List<anilist.AniListMediaItem> _anilistTrending = const [];
  bool _loading = true;
  String? _error;

  /// What is shown comes from another time: the sources did not answer.
  bool _old = false;
  Future<void>? _running;

  int _anilistSeen = anilistChanges.value;
  Timer? _renewal;
  DateTime _asked = DateTime.now();

  /// The home follows what comes out even when nobody leaves it. What is on
  /// screen stays until the answer is there.
  void _renew() {
    final state = WidgetsBinding.instance.lifecycleState;
    final hidden =
        state == AppLifecycleState.hidden || state == AppLifecycleState.paused;
    if (!shown || hidden || watching.value) return;
    final lifetime = savingData ? _feedLifetime * 4 : _feedLifetime;
    if (DateTime.now().difference(_asked) > lifetime) unawaited(_load());
  }

  @override
  void dispose() {
    _renewal?.cancel();
    super.dispose();
  }

  @override
  void onShown() {
    if (_anilistSeen != anilistChanges.value) {
      _anilistSeen = anilistChanges.value;
      unawaited(_loadAniList());
    }
    final loadedAt = _sessionFeedAt;
    if (loadedAt == null ||
        DateTime.now().difference(loadedAt) > _feedLifetime) {
      unawaited(_load());
    } else {
      unawaited(_refreshHistory());
    }
  }

  @override
  void initState() {
    super.initState();
    _renewal = Timer.periodic(const Duration(minutes: 1), (_) => _renew());
    unawaited(_loadMatchDetails());
    final loadedAt = _sessionFeedAt;
    if (loadedAt != null &&
        _feed != null &&
        DateTime.now().difference(loadedAt) < _feedLifetime) {
      _loading = false;
      unawaited(_refreshHistory());
      unawaited(_loadAniList());
    } else {
      _load();
    }
  }

  Future<void> _refreshHistory() async {
    final history = await _loadHistory();
    if (mounted) setState(() => _history = history);
  }

  /// Show the rails of the previous session while the network answers.
  Future<void> _showCachedFeed() async {
    if (_feed != null) return;
    try {
      final cached = await cachedHomeFeed(language: _language);
      if (!mounted || _feed != null || cached.sections.isEmpty) return;
      setState(() {
        _feed = cached;
        _loading = false;
      });
    } catch (_) {
      // First launch or unreadable cache: wait for the network.
    }
  }

  void _addPart(HomeFeed part) {
    if (!mounted || part.sections.isEmpty) return;
    setState(() {
      _feed = _mergeFeed(part);
      _loading = false;
    });
    if (_lacksMatchDetails) unawaited(_loadMatchDetails());
  }

  void _dropMatches() {
    final feed = _feed;
    if (!mounted || feed == null) return;
    setState(() {
      _feed = HomeFeed(
        sections: [
          for (final section in feed.sections)
            if (section.title != 'Live TV') section,
        ],
      );
    });
  }

  /// Replace the rails that were loaded again and keep the others, always in
  /// the same order.
  HomeFeed _mergeFeed(HomeFeed fresh) {
    final sections = {
      for (final section in _feed?.sections ?? const <HomeSection>[])
        section.title: section,
      for (final section in fresh.sections) section.title: section,
    }.values.toList();
    int rank(HomeSection section) {
      final index = _railOrder.indexOf(section.title);
      return index < 0 ? _railOrder.length : index;
    }

    sections.sort((left, right) => rank(left).compareTo(rank(right)));
    return HomeFeed(sections: sections);
  }

  Future<List<HistoryEntry>> _loadHistory() async {
    try {
      return await continueWatching(limit: 20)
          .timeout(const Duration(seconds: 8));
    } catch (_) {
      return const [];
    }
  }

  /// The home rail only carries one crest per match; the schedule knows both
  /// and the broadcast details, kept by event id. What is on disk may be of
  /// another day: the network is only asked when a match on screen is missing.
  Future<void> _loadMatchDetails() async {
    if (_loadingMatchDetails) return;
    _loadingMatchDetails = true;
    try {
      if (_matchDetails.isEmpty) {
        _keepMatches(
          await sportMatches(cached: true).timeout(const Duration(seconds: 2)),
        );
      }
      final asked = _matchesAsked;
      if (!mounted ||
          !_lacksMatchDetails ||
          (asked != null &&
              DateTime.now().difference(asked) < const Duration(minutes: 5))) {
        return;
      }
      _matchesAsked = DateTime.now();
      _keepMatches(
        await sportMatches(cached: false).timeout(const Duration(seconds: 14)),
      );
    } catch (_) {
      // The detail page can look it up on its own.
    } finally {
      _loadingMatchDetails = false;
    }
  }

  bool get _lacksMatchDetails => (_feed?.sections ?? const <HomeSection>[]).any(
    (section) =>
        section.title == 'Live TV' &&
        section.items.any((card) => !_matchDetails.containsKey(card.url)),
  );

  void _keepMatches(List<SportMatch> matches) {
    if (!mounted || matches.isEmpty) return;
    setState(() {
      _matchDetails = {
        for (final match in matches)
          for (final id in match.url.split(','))
            if (id.isNotEmpty) id: match,
      };
    });
  }

  /// One at a time: a second request waits for the first.
  Future<void> _load() =>
      _running ??= _loadAll().whenComplete(() => _running = null);

  Future<void> _loadAll() async {
    _asked = DateTime.now();
    if (mounted) {
      setState(() {
        _loading = _feed == null;
        _error = null;
      });
    }
    // Local data and optional rails never wait for the catalogue.
    unawaited(_refreshHistory());
    unawaited(_loadAniList());
    final cached = _showCachedFeed();
    Object? failure;
    var answered = 0;
    try {
      // Every part shows up as soon as its source answers. One that fails
      // leaves the others, and what was known of it.
      await Future.wait([
        for (final part in _homeParts)
          homePart(name: part, language: _language)
              .timeout(const Duration(seconds: 40))
              .then((feed) {
                // Matches taken back by the service must leave the page too.
                if (part == 'live' && feed.sections.isEmpty) _dropMatches();
                if (feed.sections.isNotEmpty) answered++;
                _addPart(feed);
              })
              .catchError((Object error) {
                failure ??= error;
              }),
        // Computed once a day; the page does without when it fails.
        forYou(language: _language)
            .timeout(const Duration(seconds: 40))
            .then(_addPart, onError: (_) {}),
      ]);
      final feed = _feed;
      if (answered == 0) {
        final error = failure;
        // A refusal can come faster than the disk.
        await cached;
        if (!mounted) return;
        final feed = _feed;
        setState(() {
          _loading = false;
          _old = feed != null;
          // An older catalogue is better than an error page.
          if (feed == null && error != null) _error = errorText(error);
        });
        return;
      }
      if (feed != null && feed.sections.isNotEmpty) {
        _sessionFeed = feed;
        _sessionFeedLanguage = _language;
        _sessionFeedAt = DateTime.now();
        unawaited(saveHomeFeed(feed: feed, language: _language));
      }
      if (mounted) {
        setState(() {
          _loading = false;
          _old = false;
        });
      }
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        // An older catalogue is better than an error page.
        if (_feed == null) _error = errorText(error);
      });
    }
  }

  Future<void> _loadAniList() async {
    // No token, invalid token or network outage: hide the rail.
    Future<List<T>> optional<T>(Future<List<T>> Function() load) async {
      try {
        return await load().timeout(const Duration(seconds: 12));
      } catch (_) {
        return const [];
      }
    }

    final (continueEntries, trending) = await (
      optional(anilist.anilistContinue),
      savingData
          ? Future.value(const <anilist.AniListMediaItem>[])
          : optional(() => anilist.anilistTrending(limit: 12)),
    ).wait;
    if (!mounted) return;
    setState(() {
      _anilistContinue = continueEntries;
      _anilistTrending = trending;
    });
  }

  Future<void> _resumeHistory(HistoryEntry entry) async {
    await resumeHistoryEntry(context, entry);
    if (mounted) unawaited(_refreshHistory());
  }

  Future<void> _openHistory(HistoryEntry entry) async {
    await openHistoryPage(context, entry);
    if (mounted) unawaited(_refreshHistory());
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
      return tr('Terminé · {0}/{1}', [entry.progress, entry.episodes]);
    }
    final next = entry.nextEpisode > 0 ? entry.nextEpisode : entry.progress + 1;
    return entry.episodes > 0
        ? tr('Épisode {0}/{1}', [next, entry.episodes])
        : tr('Épisode {0}', [next]);
  }

  /// New films and new series, one of each in turn.
  List<MediaCard> _heroCards() {
    final sections = _feed?.sections ?? const <HomeSection>[];
    List<MediaCard> rail(List<String> titles) => [
      for (final section in sections)
        if (titles.contains(section.title))
          for (final card in section.items)
            if (card.image.isNotEmpty) card,
    ].take(5).toList();
    final films = rail(['Nouveaux films', 'Films']);
    final series = rail(['Nouvelles séries', 'Séries']);
    return [
      for (var index = 0; index < 5; index++) ...[
        if (index < films.length) films[index],
        if (index < series.length) series[index],
      ],
    ];
  }

  /// Only those of the rails of new titles.
  bool _isNew(MediaCard card) => (_feed?.sections ?? const <HomeSection>[]).any(
    (section) =>
        const {'Nouveaux films', 'Nouvelles séries'}.contains(section.title) &&
        section.items.any((item) => item.url == card.url),
  );

  void _historyMenu(HistoryEntry entry) => unawaited(
    showHistoryMenu(context, entry, () {
      if (mounted) unawaited(_refreshHistory());
    }),
  );

  @override
  Widget build(BuildContext context) {
    final feed = _feed;
    final gutter = pagePadding(context).left;
    return RefreshIndicator(
      color: AppColors.accent,
      backgroundColor: AppColors.surface,
      onRefresh: _load,
      child: SmoothScroll(
        builder: (context, controller) => CustomScrollView(
          controller: controller,
          physics: const AlwaysScrollableScrollPhysics(),
          slivers: [
            if (_loading)
              const SliverToBoxAdapter(child: _HomeLoading())
            else if (_error != null)
              SliverPadding(
                padding:
                    pagePadding(context) +
                    EdgeInsets.only(top: MediaQuery.paddingOf(context).top),
                sliver: SliverToBoxAdapter(
                  child: EmptyState(
                    icon: Icons.cloud_off_rounded,
                    title: tr('Le catalogue n’a pas répondu'),
                    message: _error!,
                    action: FilledButton.icon(
                      onPressed: _load,
                      icon: const Icon(Icons.refresh_rounded, size: 18),
                      label: Text(tr('Réessayer')),
                    ),
                  ),
                ),
              )
            else if (feed == null || feed.sections.isEmpty)
              SliverPadding(
                padding:
                    pagePadding(context) +
                    EdgeInsets.only(top: MediaQuery.paddingOf(context).top),
                sliver: SliverToBoxAdapter(
                  child: EmptyState(
                    icon: Icons.movie_filter_rounded,
                    title: tr('Rien à afficher pour le moment'),
                    message: tr(
                      'Les sources sont peut-être momentanément indisponibles. Réessaie dans un instant.',
                    ),
                    action: FilledButton.icon(
                      onPressed: _load,
                      icon: const Icon(Icons.refresh_rounded, size: 18),
                      label: Text(tr('Réessayer')),
                    ),
                  ),
                ),
              )
            else ...[
              if (_old)
                SliverToBoxAdapter(
                  child: SafeArea(
                    bottom: false,
                    child: Padding(
                      padding: EdgeInsets.fromLTRB(gutter, 8, gutter, 4),
                      child: Row(
                        children: [
                          const Icon(
                            Icons.cloud_off_rounded,
                            size: 18,
                            color: AppColors.warning,
                          ),
                          const SizedBox(width: 10),
                          Expanded(
                            child: Text(
                              tr(
                                'Pas de connexion : voici le dernier catalogue connu.',
                              ),
                            ),
                          ),
                          TextButton(
                            onPressed: _load,
                            child: Text(tr('Réessayer')),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              SliverToBoxAdapter(
                child: RepaintBoundary(
                  child: _HeroCarousel(
                    cards: _heroCards(),
                    isNew: _isNew,
                    onPlay: (card) =>
                        _openDetail(context, card, autoplay: true),
                    onDetails: (card) => _openDetail(context, card),
                    onSearch: () => context.go('/search'),
                  ),
                ),
              ),
              const SliverToBoxAdapter(child: SizedBox(height: 26)),
              // Built as they come into view.
              SliverList.list(
                children: [
                  if (_history.isNotEmpty)
                    _HistoryRail(
                      history: _history,
                      onTap: _resumeHistory,
                      onTitle: _openHistory,
                      onMenu: _historyMenu,
                      gutter: gutter,
                    ),
                  if (_anilistContinue.isNotEmpty)
                    _AniListRail(
                      title: tr('Continuer depuis AniList'),
                      gutter: gutter,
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
                  for (final section in feed.sections)
                    _Rail(
                      section: section,
                      gutter: gutter,
                      matchDetails: _matchDetails,
                    ),
                  if (_anilistTrending.isNotEmpty)
                    _AniListRail(
                      title: tr('Tendances AniList'),
                      gutter: gutter,
                      items: [
                        for (final media in _anilistTrending)
                          _AniListItem(
                            id: media.id.toString(),
                            title: media.title,
                            image: media.image,
                            subtitle: media.year,
                            rating: media.rating,
                          ),
                      ],
                      onTap: _openAniList,
                    ),
                ],
              ),
              // The end of the page stops above the menu.
              SliverToBoxAdapter(
                child: SizedBox(height: MediaQuery.paddingOf(context).bottom),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

void _openDetail(
  BuildContext context,
  MediaCard card, {
  bool autoplay = false,
  SportMatch? match,
}) {
  context.push(
    Uri(
      path: '/detail',
      queryParameters: {
        'source': card.source,
        'url': card.url,
        'kind': card.kind,
        'title': card.title,
        'image': match == null || match.homeLogo.isEmpty
            ? card.image
            : match.homeLogo,
        if (match != null) ...{
          'homeLogo': match.homeLogo,
          'awayLogo': match.awayLogo,
          'homeTeam': match.home,
          'awayTeam': match.away,
          'championship': match.championship,
          'channels': match.channels.join(' · '),
          'start': '${match.start}',
          'end': '${match.end}',
        },
        if (autoplay) 'autoplay': '1',
      },
    ).toString(),
  );
}

class _HistoryRail extends StatelessWidget {
  const _HistoryRail({
    required this.history,
    required this.onTap,
    required this.onTitle,
    required this.onMenu,
    required this.gutter,
  });

  final List<HistoryEntry> history;
  final Future<void> Function(HistoryEntry entry) onTap;
  final Future<void> Function(HistoryEntry entry) onTitle;
  final void Function(HistoryEntry entry) onMenu;
  final double gutter;

  static String _where(HistoryEntry entry) {
    final episode = entry.episodeTitle;
    if (entry.seasonTitle == 'Movie' || entry.seasonTitle == 'Film') {
      final left = ((entry.duration - entry.position) / 60).round();
      return entry.watched || left <= 0 ? '' : tr('Reste {0} min', [left]);
    }
    if (episode.isEmpty) return trName(entry.seasonTitle);
    return entry.seasonTitle == entry.seriesTitle
        ? trName(episode)
        : '${trName(entry.seasonTitle)}, ${trName(episode)}';
  }

  @override
  Widget build(BuildContext context) => Rail(
    title: tr('Continuer à regarder'),
    gutter: gutter,
    onMore: () => context.go('/library'),
    itemCount: history.length,
    itemBuilder: (context, index) {
      final entry = history[index];
      return PosterCard(
        image: entry.image,
        title: entry.seriesTitle,
        subtitle: _where(entry),
        icon: Icons.play_circle_outline_rounded,
        watched: entry.watched,
        progress: entry.duration > 0
            ? (entry.position / entry.duration).clamp(0.0, 1.0)
            : 0,
        onTap: () => onTap(entry),
        onTitle: () => onTitle(entry),
        onMenu: () => onMenu(entry),
      );
    },
  );
}

/// The shape of the page while it loads.
class _HomeLoading extends StatelessWidget {
  const _HomeLoading();

  @override
  Widget build(BuildContext context) {
    final gutter = pagePadding(context).left;
    final width = Rail.posterWidth(context);
    Widget block(double width, double height) => Container(
      width: width,
      height: height,
      decoration: BoxDecoration(
        color: AppColors.surface,
        borderRadius: BorderRadius.circular(10),
      ),
    );
    return Semantics(
      label: tr('Chargement des films et séries…'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const LinearProgressIndicator(
            minHeight: 2,
            color: AppColors.accent,
            backgroundColor: Colors.transparent,
          ),
          SizedBox(
            height: _heroHeight(context),
            child: Align(
              alignment: Alignment.bottomLeft,
              child: Padding(
                padding: EdgeInsets.all(gutter),
                child: block(280, 46),
              ),
            ),
          ),
          for (var row = 0; row < 2; row++) ...[
            Padding(
              padding: EdgeInsets.fromLTRB(gutter, 0, gutter, 14),
              child: block(180, 22),
            ),
            SizedBox(
              height: width * 1.5 + 40,
              child: ListView.builder(
                scrollDirection: Axis.horizontal,
                physics: const NeverScrollableScrollPhysics(),
                padding: EdgeInsets.only(left: gutter),
                itemExtent: width + 12,
                itemBuilder: (context, index) => Align(
                  alignment: Alignment.topLeft,
                  child: block(width, width * 1.5),
                ),
              ),
            ),
          ],
        ],
      ),
    );
  }
}

/// Leaves the first row of posters in sight.
double _heroHeight(BuildContext context) {
  final size = MediaQuery.sizeOf(context);
  return size.width < 760
      // Behind the clock and the title of the application too.
      ? (size.height * 0.55).clamp(360, 560) + MediaQuery.paddingOf(context).top
      : (size.height * 0.68).clamp(400, 680);
}

/// Large banner that goes through the new titles by itself.
class _HeroCarousel extends StatefulWidget {
  const _HeroCarousel({
    required this.cards,
    required this.isNew,
    required this.onPlay,
    required this.onDetails,
    required this.onSearch,
  });

  final List<MediaCard> cards;
  final bool Function(MediaCard card) isNew;
  final void Function(MediaCard card) onPlay;
  final void Function(MediaCard card) onDetails;
  final VoidCallback onSearch;

  @override
  State<_HeroCarousel> createState() => _HeroCarouselState();
}

class _HeroCarouselState extends State<_HeroCarousel> {
  int _index = 0;
  bool _hovered = false;
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    _schedule();
  }

  @override
  void didUpdateWidget(_HeroCarousel oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (_index >= widget.cards.length) _index = 0;
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  void _schedule() {
    _timer?.cancel();
    _timer = Timer(const Duration(seconds: 8), () {
      if (!mounted) return;
      // Stay put under the mouse and while another page covers this one.
      final shown = TickerMode.getNotifier(context).value;
      // Nothing moves by itself for those who asked for less movement.
      final still = MediaQuery.disableAnimationsOf(context);
      if (_hovered || !shown || still) {
        _schedule();
      } else {
        _go(1);
      }
    });
  }

  void _go(int step) {
    final count = widget.cards.length;
    if (count > 1) {
      setState(() => _index = (_index + step) % count);
      final next = widget.cards[(_index + 1) % count];
      unawaited(
        precacheImage(
          _heroImage(context, _heroImageUrl(next.image)),
          context,
          onError: (_, _) {},
        ),
      );
    }
    _schedule();
  }

  @override
  Widget build(BuildContext context) {
    final cards = widget.cards;
    final card = cards.isEmpty ? null : cards[_index];
    final several = cards.length > 1;
    final wide = MediaQuery.sizeOf(context).width >= 760;
    final gutter = pagePadding(context).left;
    return MouseRegion(
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onHorizontalDragEnd: (details) {
          final speed = details.primaryVelocity ?? 0;
          if (speed.abs() > 120) _go(speed < 0 ? 1 : -1);
        },
        child: Stack(
          children: [
            if (wide)
              Positioned.fill(child: AmbientLight(image: card?.image ?? '')),
            AnimatedSwitcher(
              duration: MediaQuery.disableAnimationsOf(context)
                  ? Duration.zero
                  : const Duration(milliseconds: 520),
              // One leaves before the other comes: two titles over each other
              // cannot be read.
              switchOutCurve: const Interval(0.6, 1),
              switchInCurve: const Interval(0.4, 1),
              child: _Hero(
                key: ValueKey(card?.url),
                card: card,
                isNew: card != null && widget.isNew(card),
                onPlay: () => widget.onPlay(card!),
                onDetails: () => widget.onDetails(card!),
                onSearch: widget.onSearch,
              ),
            ),
            if (several)
              Positioned(
                left: wide ? gutter : 0,
                right: wide ? null : 0,
                bottom: 4,
                child: Row(
                  mainAxisAlignment: MainAxisAlignment.center,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    for (var index = 0; index < cards.length; index++)
                      GestureDetector(
                        behavior: HitTestBehavior.opaque,
                        onTap: () => _go(index - _index),
                        child: Padding(
                          padding: const EdgeInsets.fromLTRB(4, 16, 4, 16),
                          child: AnimatedContainer(
                            duration: const Duration(milliseconds: 250),
                            width: index == _index ? 26 : 12,
                            height: 6,
                            decoration: BoxDecoration(
                              color: index == _index
                                  ? AppColors.accent
                                  : Colors.white30,
                              borderRadius: BorderRadius.circular(3),
                            ),
                          ),
                        ),
                      ),
                  ],
                ),
              ),
            // A phone is swiped; elsewhere the arrows are always there.
            if (several && (wide || _hovered))
              for (final step in const [-1, 1])
                Positioned(
                  left: step < 0 ? 8 : null,
                  right: step > 0 ? 8 : null,
                  top: 0,
                  bottom: 0,
                  child: Center(
                    child: IconButton.filled(
                      style: IconButton.styleFrom(
                        backgroundColor: Colors.black54,
                        foregroundColor: Colors.white,
                      ),
                      tooltip: step < 0 ? tr('Précédent') : tr('Suivant'),
                      onPressed: () => _go(step),
                      icon: Icon(
                        step < 0
                            ? Icons.chevron_left_rounded
                            : Icons.chevron_right_rounded,
                      ),
                    ),
                  ),
                ),
          ],
        ),
      ),
    );
  }
}

/// The small poster, already loaded for the rails, then the large one.
class _HeroImage extends StatelessWidget {
  const _HeroImage(this.image, {this.alignment = Alignment.center});

  final String image;
  final Alignment alignment;

  @override
  Widget build(BuildContext context) {
    return Stack(
      fit: StackFit.expand,
      children: [
        for (final url in {image, _heroImageUrl(image)})
          Image(
            image: _heroImage(context, url),
            fit: BoxFit.cover,
            alignment: alignment,
            gaplessPlayback: true,
            filterQuality: FilterQuality.medium,
            errorBuilder: (context, error, stackTrace) => const SizedBox(),
          ),
      ],
    );
  }
}

class _Hero extends StatelessWidget {
  const _Hero({
    super.key,
    required this.card,
    required this.isNew,
    required this.onPlay,
    required this.onDetails,
    required this.onSearch,
  });

  final MediaCard? card;
  final bool isNew;
  final VoidCallback onPlay;
  final VoidCallback onDetails;
  final VoidCallback onSearch;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final card = this.card;
    final hasImage = card != null && card.image.isNotEmpty;
    final wide = MediaQuery.sizeOf(context).width >= 760;
    final gutter = pagePadding(context).left;
    final height = _heroHeight(context);
    final copy = Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: wide
          ? CrossAxisAlignment.start
          : CrossAxisAlignment.center,
      children: [
        Text(
          card?.title ?? tr('Tout le streaming,\nsans abonnement.'),
          maxLines: wide ? 3 : 2,
          overflow: TextOverflow.ellipsis,
          textAlign: wide ? TextAlign.start : TextAlign.center,
          style: wide && height > 460
              ? textTheme.displayLarge
              : textTheme.headlineSmall,
        ),
        const SizedBox(height: 10),
        Text(
          card == null
              ? tr(
                  'Films, séries et live TV réunis dans une interface lisible.',
                )
              : card.kind == 'series'
              ? (isNew ? tr('Nouvelle série') : tr('Série'))
              : (isNew ? tr('Nouveau film') : tr('Film')),
          style: textTheme.bodyLarge?.copyWith(
            color: AppColors.text.withValues(alpha: 0.75),
          ),
        ),
        const SizedBox(height: 22),
        Wrap(
          spacing: 12,
          runSpacing: 12,
          children: [
            if (card != null)
              FilledButton.icon(
                onPressed: onPlay,
                icon: const Icon(Icons.play_arrow_rounded, size: 24),
                label: Text(tr('Regarder')),
              ),
            OutlinedButton.icon(
              onPressed: card == null ? onSearch : onDetails,
              icon: Icon(
                card == null
                    ? Icons.search_rounded
                    : Icons.info_outline_rounded,
                size: 20,
              ),
              label: Text(card == null ? tr('Rechercher') : tr('Plus d’infos')),
            ),
          ],
        ),
      ],
    );
    return SizedBox(
      height: height,
      width: double.infinity,
      child: Stack(
        fit: StackFit.expand,
        children: [
          // A phone is as upright as a poster: it fills the screen.
          if (hasImage && !wide) ...[
            _HeroImage(card.image, alignment: Alignment.topCenter),
            const DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  stops: [0.4, 0.76, 0.98],
                  colors: [Color(0x000B0B0F), Color(0xD90B0B0F), AppColors.bg],
                ),
              ),
            ),
          ],
          if (wide)
            Padding(
              padding: EdgeInsets.fromLTRB(gutter, 32, gutter + 24, 48),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.end,
                children: [
                  Expanded(child: copy),
                  const SizedBox(width: 48),
                  if (hasImage)
                    AspectRatio(
                      aspectRatio: 2 / 3,
                      child: DecoratedBox(
                        decoration: const BoxDecoration(
                          boxShadow: [
                            BoxShadow(
                              color: Color(0x99000000),
                              blurRadius: 40,
                              offset: Offset(0, 18),
                            ),
                          ],
                        ),
                        child: ClipRRect(
                          borderRadius: BorderRadius.circular(12),
                          child: _HeroImage(card.image),
                        ),
                      ),
                    )
                  else
                    const BrandMark(size: 120),
                ],
              ),
            )
          else
            Positioned(left: gutter, right: gutter, bottom: 40, child: copy),
        ],
      ),
    );
  }
}

class _Rail extends StatelessWidget {
  const _Rail({
    required this.section,
    required this.gutter,
    this.matchDetails = const {},
  });

  final HomeSection section;
  final double gutter;
  final Map<String, SportMatch> matchDetails;

  @override
  Widget build(BuildContext context) {
    final live = section.title == 'Live TV';
    return Rail(
      title: tr(section.title),
      gutter: gutter,
      itemWidth: live ? 270 : null,
      height: live ? 190 : null,
      onMore: switch (section.title) {
        'Live TV' => () => context.go('/live?tab=matches'),
        'Animes' => () => context.go('/schedule'),
        // Every rail that does not fit on the screen opens on a whole page.
        _ =>
          section.items.length < 7
              ? null
              : () => context.push('/collection', extra: section),
      },
      itemCount: section.items.length,
      itemBuilder: (context, index) {
        final card = section.items[index];
        if (live) {
          return _LiveCard(card: card, match: matchDetails[card.url]);
        }
        return PosterCard(
          card: card,
          image: card.image,
          title: card.title,
          // The languages of an anime help to choose; the name of the source
          // does not.
          subtitle: card.subtitle.startsWith('Anime · ')
              ? card.subtitle.substring('Anime · '.length)
              : '',
          icon: card.kind == 'movie' ? Icons.movie_rounded : Icons.tv_rounded,
          onTap: () => _openDetail(context, card),
        );
      },
    );
  }
}

class _LiveCard extends StatelessWidget {
  const _LiveCard({required this.card, this.match});

  final MediaCard card;
  final SportMatch? match;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final isLive = card.subtitle.startsWith('EN DIRECT');
    final detail = match;
    return SizedBox(
      width: 270,
      child: InkWell(
        borderRadius: BorderRadius.circular(18),
        onTap: () => _openDetail(context, card, match: detail),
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
                    padding: const EdgeInsets.symmetric(
                      horizontal: 8,
                      vertical: 4,
                    ),
                    decoration: BoxDecoration(
                      color: (isLive ? AppColors.error : AppColors.warning)
                          .withValues(alpha: 0.18),
                      borderRadius: BorderRadius.circular(99),
                    ),
                    child: Text(
                      isLive ? tr('EN DIRECT') : tr('À VENIR'),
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
                  const Icon(
                    Icons.sports_soccer_rounded,
                    color: AppColors.accent,
                    size: 20,
                  ),
                ],
              ),
              const Spacer(),
              if (detail != null)
                Row(
                  children: [
                    _HomeTeamLogo(logo: detail.homeLogo),
                    Padding(
                      padding: const EdgeInsets.symmetric(horizontal: 8),
                      child: Text(
                        'VS',
                        style: TextStyle(
                          fontFamily: 'Inter',
                          fontSize: 10,
                          fontWeight: FontWeight.w800,
                          color: AppColors.accent,
                        ),
                      ),
                    ),
                    _HomeTeamLogo(logo: detail.awayLogo),
                  ],
                )
              else if (card.image.isNotEmpty)
                SizedBox(
                  width: 52,
                  height: 52,
                  child: ClipOval(
                    child: Image(
                      image: ResizeImage(
                        PosterProvider(card.image),
                        width: 104,
                      ),
                      fit: BoxFit.cover,
                      errorBuilder: (context, error, stackTrace) => const Icon(
                        Icons.sports_soccer_rounded,
                        color: AppColors.border,
                        size: 36,
                      ),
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
                card.subtitle.replaceFirst('EN DIRECT', tr('EN DIRECT')),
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

class _HomeTeamLogo extends StatelessWidget {
  const _HomeTeamLogo({required this.logo});

  final String logo;

  @override
  Widget build(BuildContext context) {
    const fallback = Icon(
      Icons.shield_rounded,
      color: AppColors.border,
      size: 28,
    );
    return SizedBox(
      width: 46,
      height: 46,
      child: logo.isEmpty
          ? fallback
          : Image(
              image: ResizeImage(PosterProvider(logo), width: 120),
              fit: BoxFit.contain,
              errorBuilder: (context, error, stackTrace) => fallback,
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
    this.rating = '',
  });

  final String rating;
  final String id;
  final String title;
  final String image;
  final String subtitle;
}

class _AniListRail extends StatelessWidget {
  const _AniListRail({
    required this.title,
    required this.gutter,
    required this.items,
    required this.onTap,
  });

  final String title;
  final double gutter;
  final List<_AniListItem> items;
  final void Function(_AniListItem item) onTap;

  @override
  Widget build(BuildContext context) => Rail(
    title: title,
    gutter: gutter,
    itemCount: items.length,
    itemBuilder: (context, index) => PosterCard(
      image: items[index].image,
      title: items[index].title,
      subtitle: items[index].subtitle,
      rating: items[index].rating,
      icon: Icons.auto_awesome_rounded,
      onTap: () => onTap(items[index]),
    ),
  );
}
