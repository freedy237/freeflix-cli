import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../design/tokens.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/search.dart';
import '../../src/rust/api/state.dart';

class SearchPage extends StatefulWidget {
  const SearchPage({super.key});

  @override
  State<SearchPage> createState() => _SearchPageState();
}

class _SearchPageState extends State<SearchPage> {
  final _controller = TextEditingController();
  String _query = '';
  bool _loading = false;
  String? _error;
  List<SearchHit>? _results;
  int _requestId = 0;
  String _typeFilter = 'all';
  String _sourceFilter = 'all';
  List<String> _recent = const [];

  @override
  void initState() {
    super.initState();
    _loadRecent();
  }

  Future<void> _loadRecent() async {
    try {
      final recent = await searchHistory().timeout(const Duration(seconds: 5));
      if (mounted) setState(() => _recent = recent);
    } catch (_) {
      // Search still works without history.
    }
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    final query = _controller.text.trim();
    final requestId = ++_requestId;
    if (query.isEmpty) {
      setState(() {
        _query = '';
        _results = null;
        _error = null;
        _loading = false;
        _typeFilter = 'all';
        _sourceFilter = 'all';
      });
      return;
    }
    setState(() {
      _query = query;
      _loading = true;
      _error = null;
      _results = null;
      _typeFilter = 'all';
      _sourceFilter = 'all';
    });
    final recent = [
      query,
      ..._recent.where((item) => item.toLowerCase() != query.toLowerCase()),
    ].take(12).toList();
    if (mounted) setState(() => _recent = recent);
    try {
      await rememberSearch(query: query).timeout(const Duration(seconds: 5));
    } catch (_) {
      // A history write must never block the search.
    }
    try {
      final hits = await searchAll(query: query).timeout(const Duration(seconds: 90));
      if (!mounted || requestId != _requestId) return;
      setState(() {
        _loading = false;
        _results = hits;
      });
    } catch (error) {
      if (!mounted || requestId != _requestId) return;
      setState(() {
        _loading = false;
        _error = '$error';
      });
    }
  }

  List<String> _availableSources() {
    final sources = <String>{
      for (final hit in _results ?? const <SearchHit>[]) hit.source,
    }.toList()
      ..sort();
    return sources;
  }

  List<SearchHit> _visibleResults() {
    final results = _results ?? const <SearchHit>[];
    final filtered = results
        .where((hit) =>
            (_typeFilter == 'all' || hit.kind == _typeFilter) &&
            (_sourceFilter == 'all' || hit.source == _sourceFilter))
        .toList();
    if (_typeFilter == 'all') {
      final order = {'movie': 0, 'series': 1, 'anime': 2};
      final indexed = filtered.asMap().entries.toList();
      indexed.sort((left, right) {
        final byKind = (order[left.value.kind] ?? 9)
            .compareTo(order[right.value.kind] ?? 9);
        return byKind != 0 ? byKind : left.key.compareTo(right.key);
      });
      return indexed.map((entry) => entry.value).toList();
    }
    return filtered;
  }

  @override
  Widget build(BuildContext context) {
    final visible = _visibleResults();
    return SafeArea(
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(32, 34, 32, 48),
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 1180),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const PageHeader(
                  title: 'Recherche',
                  subtitle: 'Dix sources, un seul moteur',
                ),
                TextField(
                  controller: _controller,
                  onSubmitted: (_) => _submit(),
                  textInputAction: TextInputAction.search,
                  decoration: InputDecoration(
                    hintText: 'Un film, une série, un anime…',
                    prefixIcon: const Icon(Icons.search_rounded),
                    suffixIcon: IconButton(
                      tooltip: 'Rechercher',
                      onPressed: _submit,
                      icon: const Icon(Icons.arrow_forward_rounded),
                    ),
                  ),
                ),
                const SizedBox(height: 16),
                const Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    InfoPill(label: 'Anime-Sama'),
                    InfoPill(label: 'French-Stream'),
                    InfoPill(label: 'Coflix'),
                    InfoPill(label: 'HiAnime'),
                    InfoPill(label: 'GoldenAnime'),
                    InfoPill(label: 'French-Manga'),
                    InfoPill(label: 'GoldenMS'),
                    InfoPill(label: 'Papystreaming'),
                    InfoPill(label: 'YTS'),
                    InfoPill(label: 'Nyaa'),
                    InfoPill(label: 'Noyau Rust · parallèle'),
                  ],
                ),
                if (_results == null && _recent.isNotEmpty) ...[
                  const SizedBox(height: 18),
                  Text(
                    'Recherches récentes',
                    style: Theme.of(context).textTheme.labelMedium,
                  ),
                  const SizedBox(height: 8),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      for (final query in _recent.take(8))
                        ActionChip(
                          label: Text(query),
                          onPressed: () {
                            _controller.text = query;
                            _submit();
                          },
                        ),
                    ],
                  ),
                ],
                const SizedBox(height: 28),
                if (_loading)
                  _Searching(query: _query)
                else if (_error != null)
                  EmptyState(
                    icon: Icons.cloud_off_rounded,
                    title: 'Le moteur n’a pas répondu',
                    message: _error!,
                    action: FilledButton.icon(
                      onPressed: _submit,
                      icon: const Icon(Icons.refresh_rounded, size: 18),
                      label: const Text('Réessayer'),
                    ),
                  )
                else if (_results == null)
                  const EmptyState(
                    icon: Icons.travel_explore_rounded,
                    title: 'Que voulez-vous regarder ?',
                    message:
                        'Tapez un titre. FreeFlix interroge Anime-Sama, French-Stream, Coflix, HiAnime, GoldenAnime, French-Manga, GoldenMS, Papystreaming, YTS et Nyaa en parallèle via le noyau Rust.',
                  )
                else if (_results!.isEmpty)
                  EmptyState(
                    icon: Icons.search_off_rounded,
                    title: 'Aucun résultat',
                    message:
                        'Rien trouvé pour « $_query ». Vérifiez l’orthographe ou essayez un titre plus court.',
                  )
                else ...[
                  Text(
                    '${visible.length} résultat${visible.length > 1 ? 's' : ''} pour « $_query »'
                    '${_typeFilter == 'all' ? '' : ' · ${_kindLabel(_typeFilter)}'}'
                    '${_sourceFilter == 'all' ? '' : ' · $_sourceFilter'}',
                    style: Theme.of(context).textTheme.titleMedium,
                  ),
                  const SizedBox(height: 14),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      Text(
                        'Trier par type',
                        style: Theme.of(context).textTheme.labelMedium,
                      ),
                      for (final option in [
                        ('all', 'Tous'),
                        ('movie', 'Films'),
                        ('series', 'Séries'),
                        ('anime', 'Animes'),
                      ])
                        ChoiceChip(
                          label: Text(option.$2),
                          selected: _typeFilter == option.$1,
                          onSelected: (_) {
                            setState(() => _typeFilter = option.$1);
                          },
                        ),
                    ],
                  ),
                  const SizedBox(height: 10),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      Text(
                        'Filtrer par source',
                        style: Theme.of(context).textTheme.labelMedium,
                      ),
                      ChoiceChip(
                        label: const Text('Toutes'),
                        selected: _sourceFilter == 'all',
                        onSelected: (_) {
                          setState(() => _sourceFilter = 'all');
                        },
                      ),
                      for (final source in _availableSources())
                        ChoiceChip(
                          label: Text(source),
                          selected: _sourceFilter == source,
                          onSelected: (_) {
                            setState(() => _sourceFilter = source);
                          },
                        ),
                    ],
                  ),
                  const SizedBox(height: 18),
                  if (visible.isEmpty)
                    EmptyState(
                      icon: Icons.filter_alt_off_rounded,
                      title: 'Aucun résultat de ce type',
                      message:
                          'Réessaie avec « Tous » ou choisis un autre filtre pour cette recherche.',
                    )
                  else
                    _ResultGrid(results: visible),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _Searching extends StatelessWidget {
  const _Searching({required this.query});

  final String query;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(26),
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
            'Recherche de « $query » sur les sources…',
            textAlign: TextAlign.center,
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

class _ResultGrid extends StatelessWidget {
  const _ResultGrid({required this.results});

  final List<SearchHit> results;

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final columns = constraints.maxWidth >= 1000
            ? 5
            : constraints.maxWidth >= 780
                ? 4
                : constraints.maxWidth >= 560
                    ? 3
                    : 2;
        final width = (constraints.maxWidth - (columns - 1) * 16) / columns;
        return Wrap(
          spacing: 16,
          runSpacing: 24,
          children: [
            for (final hit in results)
              SizedBox(width: width, child: _SearchResultCard(hit: hit)),
          ],
        );
      },
    );
  }
}

class _SearchResultCard extends StatelessWidget {
  const _SearchResultCard({required this.hit});

  final SearchHit hit;

  @override
  Widget build(BuildContext context) {
    return InkWell(
      borderRadius: BorderRadius.circular(16),
      onTap: () => _openDetail(context, hit),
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
                  _Poster(hit: hit),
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
                        _kindLabel(hit.kind),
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
          const SizedBox(height: 10),
          Text(
            hit.title,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
            style: Theme.of(context).textTheme.titleSmall,
          ),
          const SizedBox(height: 4),
          Row(
            children: [
              Icon(_sourceIcon(hit.source), size: 13, color: AppColors.info),
              const SizedBox(width: 5),
              Expanded(
                child: Text(
                  hit.source,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: Theme.of(context).textTheme.labelMedium,
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

void _openDetail(BuildContext context, SearchHit hit) {
  context.push(
    Uri(
      path: '/detail',
      queryParameters: {
        'source': hit.source,
        'url': hit.url,
        'kind': hit.kind,
        'title': hit.title,
        'image': hit.image,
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

IconData _sourceIcon(String source) {
  return switch (source) {
    'Anime-Sama' => Icons.auto_awesome_rounded,
    'French-Stream' => Icons.movie_filter_rounded,
    'Coflix' => Icons.theaters_rounded,
    'GoldenMS' => Icons.star_rounded,
    'Papystreaming' => Icons.local_movies_rounded,
    'YTS' => Icons.movie_rounded,
    'Nyaa' => Icons.waves_rounded,
    _ => Icons.play_circle_outline_rounded,
  };
}

class _Poster extends StatelessWidget {
  const _Poster({required this.hit});

  final SearchHit hit;

  @override
  Widget build(BuildContext context) {
    if (hit.image.isEmpty) {
      return _PosterFallback(source: hit.source);
    }
    return Image.network(
      hit.image,
      fit: BoxFit.cover,
      errorBuilder: (context, error, stackTrace) =>
          _PosterFallback(source: hit.source),
      loadingBuilder: (context, child, loadingProgress) {
        if (loadingProgress == null) return child;
        return Container(
          color: AppColors.surfaceAlt,
          alignment: Alignment.center,
          child: const SizedBox(
            width: 22,
            height: 22,
            child: CircularProgressIndicator(strokeWidth: 2),
          ),
        );
      },
    );
  }
}

class _PosterFallback extends StatelessWidget {
  const _PosterFallback({required this.source});

  final String source;

  @override
  Widget build(BuildContext context) {
    return Container(
      decoration: const BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [AppColors.surfaceAlt, AppColors.surface],
        ),
      ),
      alignment: Alignment.center,
      child: Icon(_sourceIcon(source), color: AppColors.border, size: 36),
    );
  }
}
