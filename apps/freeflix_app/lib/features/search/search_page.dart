import 'dart:async';

import 'package:shared_preferences/shared_preferences.dart';

import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../design/smooth_scroll.dart';
import '../../core/i18n.dart';
import '../../core/download_names.dart';
import '../../core/source_pace.dart';
import '../../core/titles.dart';
import '../../core/error_text.dart';
import '../../core/prefs.dart';
import '../../design/rail.dart';
import '../../design/tokens.dart';
import '../../design/columns.dart';
import '../../design/poster.dart';
import '../../design/touches.dart';
import '../home/home_page.dart' show suggestedSections;
import '../../design/widgets.dart';
import '../../src/rust/api/search.dart';
import '../../src/rust/api/state.dart';
import '../../core/device.dart';

const _searchSources = <String>[
  'Anime-Sama',
  'French-Stream',
  'Coflix',
  'HiAnime',
  'French-Manga',
  'GoldenMS',
];

const _frAnimeSources = <String>[
  'Anime-Sama',
  'French-Manga',
  'HiAnime',
  'French-Stream',
  'Coflix',
  'GoldenMS',
];

const _frCinemaSources = <String>[
  'French-Stream',
  'Coflix',
  'GoldenMS',
  'Anime-Sama',
  'HiAnime',
  'French-Manga',
];

const _enAnimeSources = <String>[
  'HiAnime',
  'Anime-Sama',
  'French-Manga',
  'French-Stream',
  'Coflix',
  'GoldenMS',
];

const _enCinemaSources = <String>[
  'GoldenMS',
  'HiAnime',
  'Anime-Sama',
  'French-Stream',
  'Coflix',
  'French-Manga',
];

String get _sourcePrefsKey =>
    'freeflix.search.providers.${contentLanguage.value}';

/// Sources of the chosen language; the others stay one click away.
Set<String> _defaultSources() => contentLanguage.value == 'en'
    ? {'GoldenMS', 'HiAnime'}
    : {'French-Stream', 'Coflix', 'Anime-Sama', 'French-Manga'};

/// Sources whose search results come without posters.
const _posterlessSources = {'French-Stream', 'Coflix'};
const _posterBatchSize = 6;

const _cacheLifetime = Duration(minutes: 10);
const _cacheMaxEntries = 120;

/// Results of one provider for one query, kept for a few minutes.
class _CachedSearch {
  _CachedSearch(this.hits, {required this.full}) : at = DateTime.now();

  List<SearchHit> hits;
  final bool full;
  final DateTime at;

  bool get isFresh => DateTime.now().difference(at) < _cacheLifetime;
}

final _searchCache = <String, _CachedSearch>{};

/// Restored when the user comes back to the search tab.
String _lastQuery = '';

/// A title to look for on every source, asked by another page.
final searchRequest = ValueNotifier<String>('');

/// Moves when the keyboard asks to type a title, from any page.
final searchAsked = ValueNotifier<int>(0);

/// The last of them that was answered: the first one opens the page too.
int _answeredAsk = 0;

String _cacheKey(String source, String query) =>
    '$source|${query.toLowerCase()}';

/// State of one provider for the current query.
class _ProviderRun {
  bool loading = true;
  bool full = false;
  String? error;
  List<SearchHit> hits = const [];
  Duration elapsed = Duration.zero;
}

/// Whether a query targets an anime, which decides the recommended sources.
///
/// An exact title wins: anime catalogues match loosely, so "from" returns
/// dozens of unrelated anime that must not outrank the series itself. The
/// majority rule only applies once every provider has answered, to keep the
/// order stable while results are still arriving.
@visibleForTesting
bool looksLikeAnimeSearch(
  String query,
  List<SearchHit> hits, {
  required bool complete,
}) {
  final wanted = query.trim().toLowerCase();
  final exact = hits.where((hit) => hit.title.trim().toLowerCase() == wanted);
  if (exact.any((hit) => hit.kind == 'anime')) return true;
  if (exact.isNotEmpty || !complete) return false;
  final anime = hits.where((hit) => hit.kind == 'anime').length;
  return anime > 0 && anime >= hits.length - anime;
}

/// The same title among [hits], whatever its season says; the wanted season
/// first when there is one.
SearchHit? sameTitle(List<SearchHit> hits, String title, {int? season}) {
  final wanted = seriesName(title);
  final same = [
    for (final hit in hits)
      if (titleMatchRank(wanted, seriesName(hit.title)) == 0) hit,
  ];
  final which = season ?? seasonIn(title);
  return same.where((hit) => seasonIn(hit.title) == which).firstOrNull ??
      same.firstOrNull;
}

final _season = RegExp(r'\s*[-–:(]?\s*(saison|season)\s*\d+.*$');
final _lastYear = RegExp(r'\s*\(?(19|20)\d\d\)?$');
final _signs = RegExp(r'[^\p{L}\p{N}]+', unicode: true);

/// The titles of the results are compared again at every letter typed and at
/// every poster that arrives: each is only cleaned once.
final _bareTitles = <String, String>{};

String _bare(String title) {
  if (_bareTitles.length > 4000) _bareTitles.clear();
  return _bareTitles[title] ??= plain(withoutLabels(title))
      .replaceAll(_season, '')
      .replaceAll(_lastYear, '')
      .replaceAll(_signs, ' ')
      .trim();
}

/// How well a title answers the query: 0 exact, 1 starts with it, 2 contains
/// it as a word, 3 anything else.
int titleMatchRank(String query, String title) {
  final wanted = _bare(query);
  final found = _bare(title);
  if (wanted.isEmpty) return 3;
  if (found == wanted) return 0;
  if (found.startsWith('$wanted ')) return 1;
  return ' $found '.contains(' $wanted ') ? 2 : 3;
}

final _wholeTitles = <String, String>{};

String _whole(String title) {
  if (_wholeTitles.length > 4000) _wholeTitles.clear();
  return _wholeTitles[title] ??= plain(withoutLabels(title))
      .replaceAll(_signs, ' ')
      .trim();
}

/// The same title on several sources makes one group, the first hit leading.
/// Seasons, and two titles of one source, stay apart.
@visibleForTesting
List<List<SearchHit>> groupHits(List<SearchHit> hits) {
  final groups = <String, List<SearchHit>>{};
  var alone = 0;
  for (final hit in hits) {
    final title = _whole(hit.title);
    final key = '${hit.kind}|$title';
    final group = groups.putIfAbsent(key, () => []);
    if (title.isEmpty || group.any((other) => other.source == hit.source)) {
      groups['$key|${alone++}'] = [hit];
    } else {
      group.add(hit);
    }
  }
  return groups.values.where((group) => group.isNotEmpty).toList();
}

class SearchPage extends StatefulWidget {
  const SearchPage({super.key});

  @override
  State<SearchPage> createState() => _SearchPageState();
}

class _SearchPageState extends State<SearchPage> {
  final _controller = TextEditingController();
  String _query = '';
  final Map<String, _ProviderRun> _runs = {};
  int _requestId = 0;
  Timer? _typing;
  bool _showSources = false;
  String _typeFilter = 'all';

  /// Empty: any.
  String _yearFilter = '';
  String _genreFilter = '';
  final Set<String> _selectedSources = _defaultSources();
  List<String> _recent = const [];
  final String _language = contentLanguage.value;

  @override
  void initState() {
    super.initState();
    _loadRecent();
    searchRequest.addListener(_answerRequest);
    searchAsked.addListener(_startTyping);
    if (searchAsked.value != _answeredAsk) _startTyping();
    if (searchRequest.value.isNotEmpty) {
      _lastQuery = searchRequest.value;
      // Answered: the same title may be asked again.
      searchRequest.value = '';
    }
    _controller.text = _lastQuery;
    _loadSources().whenComplete(() {
      if (!mounted) return;
      if (_lastQuery.isNotEmpty && _query.isEmpty) {
        unawaited(_submit());
      } else {
        unawaited(_prewarm());
      }
    });
  }

  final _field = FocusNode(debugLabel: 'search');

  /// What was typed is selected: another title takes its place at once.
  void _startTyping() {
    _answeredAsk = searchAsked.value;
    // The page is only being shown: its field sleeps until then.
    WidgetsBinding.instance
      ..addPostFrameCallback((_) {
        if (!mounted) return;
        _field.requestFocus();
        _controller.selection = TextSelection(
          baseOffset: 0,
          extentOffset: _controller.text.length,
        );
      })
      ..ensureVisualUpdate();
  }

  bool get _filtered =>
      _typeFilter != 'all' || _yearFilter.isNotEmpty || _genreFilter.isNotEmpty;

  void _dropFilters() => setState(() {
    _typeFilter = 'all';
    _yearFilter = _genreFilter = '';
  });

  Future<void> _prewarm() async {
    if (!mounted || !_selectedSources.contains('French-Stream')) return;
    try {
      await prewarmSearch();
    } catch (_) {
      // Only an optimisation: the search downloads the catalogue itself.
    }
  }

  Future<void> _loadSources() async {
    try {
      final prefs = await SharedPreferences.getInstance();
      final saved = prefs.getStringList(_sourcePrefsKey);
      if (!mounted || saved == null) return;
      final known = saved.where(_searchSources.contains).toSet();
      setState(() {
        if (saved.isEmpty) {
          _selectedSources.clear();
        } else if (known.isNotEmpty) {
          _selectedSources
            ..clear()
            ..addAll(known);
        } else {
          // The saved selection only contained sources removed from the app.
          _selectedSources
            ..clear()
            ..addAll(_defaultSources());
        }
      });
    } catch (_) {
      // Preferences are optional; the default selection stays usable.
    }
  }

  Future<void> _persistSources() async {
    try {
      final prefs = await SharedPreferences.getInstance();
      await prefs.setStringList(
        _sourcePrefsKey,
        _searchSources.where(_selectedSources.contains).toList(),
      );
    } catch (_) {
      // A preference write must never block a search.
    }
  }

  void _setAllSources(bool all) {
    setState(() {
      if (all) {
        _selectedSources.addAll(_searchSources);
      } else {
        _selectedSources.clear();
      }
    });
    unawaited(_persistSources());
    if (all) _runMissingSources();
  }

  void _toggleSource(String source, bool selected) {
    setState(() {
      if (selected) {
        _selectedSources.add(source);
      } else {
        _selectedSources.remove(source);
      }
    });
    unawaited(_persistSources());
    if (selected) _runMissingSources();
  }

  /// Query the providers enabled after the search was started.
  void _runMissingSources() {
    if (_query.isEmpty) return;
    for (final source in _searchSources) {
      if (_selectedSources.contains(source) && !_runs.containsKey(source)) {
        unawaited(_runSource(source, _requestId));
      }
    }
  }

  Iterable<_ProviderRun> get _activeRuns => _runs.entries
      .where((entry) => _selectedSources.contains(entry.key))
      .map((entry) => entry.value);

  bool get _loading => _activeRuns.any((run) => run.loading);

  List<SearchHit> get _hits => [for (final run in _activeRuns) ...run.hits];

  bool get _animeMode =>
      _typeFilter == 'anime' ||
      looksLikeAnimeSearch(_query, _hits, complete: !_loading);

  List<String> get _recommendedSources => _paceOfSearch.order(
    _animeMode
        ? (_language == 'fr' ? _frAnimeSources : _enAnimeSources)
        : (_language == 'fr' ? _frCinemaSources : _enCinemaSources),
  );

  late final SourcePace _pace = SourcePace.read(prefs.sourcePace);

  /// As it was when the search started: results do not change places under
  /// the finger.
  late SourcePace _paceOfSearch = SourcePace.read(prefs.sourcePace);

  void _keepPace() =>
      // Nothing on the screen depends on it.
      unawaited(
        prefs
            .set('search.pace', _pace.write(), quietly: true)
            .catchError((_) {}),
      );

  int _sourceRank(String source) {
    final index = _recommendedSources.indexOf(source);
    if (index >= 0) return index;
    return _searchSources.contains(source) ? 90 : 95;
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
    _typing?.cancel();
    searchRequest.removeListener(_answerRequest);
    searchAsked.removeListener(_startTyping);
    _field.dispose();
    _controller.dispose();
    _suggesting?.cancel();
    super.dispose();
  }

  /// Search while typing, once the user pauses.
  List<String> _suggestions = const [];
  Timer? _suggesting;

  /// Text already searched: its late proposals are not shown.
  String _chosen = '';

  /// Titles already seen first: they are there without a connection.
  Iterable<String> get _knownTitles => [
    for (final section in suggestedSections)
      for (final card in section.items) seriesName(card.title),
    ..._recent,
  ];

  void _suggest(String text) {
    _suggesting?.cancel();
    _chosen = '';
    final wanted = plain(text).trim();
    if (wanted.length < 2) {
      if (_suggestions.isNotEmpty) setState(() => _suggestions = const []);
      return;
    }
    List<String> merge(Iterable<String> others) => {
      for (final title in [
        ..._knownTitles.where((title) => plain(title).contains(wanted)),
        ...others,
      ])
        if (plain(title).trim() != wanted) plain(title): title,
    }.values.take(6).toList();
    setState(() => _suggestions = merge(const []));
    if (savingData) return;
    _suggesting = Timer(const Duration(milliseconds: 220), () async {
      try {
        final found = await suggestTitles(query: text);
        if (mounted && _controller.text == text && _chosen != text) {
          setState(() => _suggestions = merge(found));
        }
      } catch (_) {
        // Typing the whole title still works.
      }
    });
  }

  void _use(String title) {
    _controller.text = title;
    // The keyboard would hide the results.
    if (isPhone && !isTv) FocusManager.instance.primaryFocus?.unfocus();
    unawaited(_submit());
  }

  /// The title that was meant, once every source has answered.
  String? _correction(List<SearchHit> visible) {
    if (_loading || _query.isEmpty) return null;
    final found = visible.any((hit) => titleMatchRank(_query, hit.title) < 3);
    if (found) return null;
    return correction(_query, [
      ..._knownTitles.where((title) => title != _query),
      ..._suggestions,
      for (final hit in visible) seriesName(hit.title),
    ]);
  }

  Future<void> _remember(List<String> queries) async {
    if (mounted) setState(() => _recent = queries);
    try {
      // The last one said is the first of the list.
      for (final query in queries.reversed) {
        await rememberSearch(query: query);
      }
    } catch (_) {
      // Only a help.
    }
  }

  Future<void> _forget(String query) async {
    final before = _recent;
    showUndo(
      context,
      query.isEmpty
          ? tr('Recherches effacées.')
          : tr('« {0} » effacé.', [query]),
      () => unawaited(_remember(before)),
    );
    setState(
      () => _recent = query.isEmpty
          ? const []
          : _recent.where((item) => item != query).toList(),
    );
    try {
      await forgetSearch(query: query);
    } catch (_) {
      // It comes back at the next start.
    }
  }

  void _clear() {
    _controller.clear();
    _suggesting?.cancel();
    _suggestions = const [];
    unawaited(_submit());
  }

  /// A menu for the values found in the results. Nothing when there is no
  /// choice to make.
  Widget? _valueFilter(
    String label,
    String current,
    List<String> values,
    ValueChanged<String> onChanged,
  ) {
    if (values.length < 2 && current.isEmpty) return null;
    return MenuAnchor(
      menuChildren: [
        MenuItemButton(onPressed: () => onChanged(''), child: Text(tr('Tous'))),
        for (final value in values)
          MenuItemButton(onPressed: () => onChanged(value), child: Text(value)),
      ],
      builder: (context, menu, _) => FilterChip(
        label: Text(current.isEmpty ? label : current),
        selected: current.isNotEmpty,
        showCheckmark: false,
        deleteIcon: const Icon(Icons.arrow_drop_down_rounded, size: 18),
        onDeleted: menu.open,
        onSelected: (_) => menu.isOpen ? menu.close() : menu.open(),
      ),
    );
  }

  List<Widget> _valueFilters() {
    final years = {
      for (final hit in _hits)
        if (hit.year.isNotEmpty) hit.year,
    }.toList()..sort((a, b) => b.compareTo(a));
    final genres = {
      for (final hit in _hits)
        for (final genre in hit.genres)
          if (genre.trim().isNotEmpty) genre,
    }.toList()..sort();
    return [
      ?_valueFilter(
        tr('Année'),
        _yearFilter,
        years,
        (value) => setState(() => _yearFilter = value),
      ),
      ?_valueFilter(
        tr('Genre'),
        _genreFilter,
        genres,
        (value) => setState(() => _genreFilter = value),
      ),
    ];
  }

  Widget _titles(Iterable<String> titles, {bool meant = false}) => Wrap(
    spacing: 8,
    runSpacing: 8,
    children: [
      for (final title in titles)
        ActionChip(
          avatar: Icon(
            meant ? Icons.auto_fix_high_rounded : Icons.search_rounded,
            size: 16,
            color: meant ? Look.accent : AppColors.muted,
          ),
          label: Text(title),
          onPressed: () => _use(title),
        ),
    ],
  );

  void _onChanged(String text) {
    _typing?.cancel();
    _suggest(text);
    if (text.trim().length < 3) return;
    _typing = Timer(const Duration(milliseconds: 650), () {
      if (mounted && _controller.text.trim() != _query) {
        unawaited(_submit(remember: false));
      }
    });
  }

  void _answerRequest() {
    if (searchRequest.value.isEmpty) return;
    _controller.text = searchRequest.value;
    searchRequest.value = '';
    unawaited(_submit());
  }

  Future<void> _submit({bool remember = true}) async {
    _typing?.cancel();
    // Chosen: no more proposals. While typing they stay.
    if (remember) {
      _suggesting?.cancel();
      _suggestions = const [];
      _chosen = _controller.text;
    }
    final query = _controller.text.trim();
    ++_requestId;
    _lastQuery = query;
    if (query.isEmpty) {
      setState(() {
        _query = '';
        _runs.clear();
        _typeFilter = 'all';
        _yearFilter = _genreFilter = '';
      });
      return;
    }
    if (_selectedSources.isEmpty) {
      ScaffoldMessenger.of(context)
        ..hideCurrentSnackBar()
        ..showSnackBar(
          SnackBar(content: Text(tr('Sélectionne au moins un fournisseur.'))),
        );
      return;
    }
    setState(() {
      // The type filter survives the same search run again.
      if (query.toLowerCase() != _query.toLowerCase()) {
        _typeFilter = 'all';
        _yearFilter = _genreFilter = '';
      }
      _query = query;
      _runs.clear();
    });
    _paceOfSearch = SourcePace.read(_pace.write());
    _runMissingSources();
    if (!remember) return;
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
  }

  /// Search one provider. Its results show up as soon as it answers, whatever
  /// the state of the others.
  Future<void> _runSource(
    String source,
    int requestId, {
    bool full = false,
    bool retried = false,
  }) async {
    final query = _query;
    final key = _cacheKey(source, query);
    final previous = _runs[source];
    final run = _ProviderRun()..hits = previous?.hits ?? const [];
    setState(() => _runs[source] = run);
    bool isCurrent() =>
        mounted && requestId == _requestId && identical(_runs[source], run);

    _searchCache.removeWhere((_, entry) => !entry.isFresh);
    var cached = _searchCache[key];
    if (cached == null || (full && !cached.full)) {
      final watch = Stopwatch()..start();
      try {
        final hits = await searchSource(
          query: query,
          source: source,
          full: full,
        );
        _pace.answered(source, watch.elapsed);
        _keepPace();
        // Keep the posters already loaded for the previous pages.
        final posters = {
          for (final hit in run.hits)
            if (hit.image.isNotEmpty) hit.url: hit.image,
        };
        cached = _CachedSearch(_withPosters(hits, posters), full: full);
        // An empty answer is often a passing block: let a new search retry.
        if (hits.isNotEmpty) {
          if (_searchCache.length >= _cacheMaxEntries) {
            _searchCache.remove(_searchCache.keys.first);
          }
          _searchCache[key] = cached;
        }
      } catch (error) {
        if (!isCurrent()) return;
        if (!retried) {
          // Often a passing refusal: ask once more, without a word.
          await Future<void>.delayed(const Duration(seconds: 2));
          if (isCurrent()) {
            await _runSource(source, requestId, full: full, retried: true);
          }
          return;
        }
        _pace.failed(source);
        _keepPace();
        setState(() {
          run.loading = false;
          run.full = previous?.full ?? false;
          run.error = errorText(error);
        });
        return;
      }
      run.elapsed = watch.elapsed;
    }
    if (!isCurrent()) return;
    final entry = cached;
    setState(() {
      run.loading = false;
      run.full = entry.full;
      run.hits = entry.hits;
    });
    // Each needs a page of its own: too much for a limited connection.
    if (_posterlessSources.contains(source) && !savingData) {
      await _loadPosters(source, run, entry, isCurrent);
    }
  }

  /// Fill the missing posters by small batches, first results first.
  Future<void> _loadPosters(
    String source,
    _ProviderRun run,
    _CachedSearch entry,
    bool Function() isCurrent,
  ) async {
    final urls = [
      for (final hit in entry.hits)
        if (hit.image.isEmpty) hit.url,
    ];
    for (var start = 0; start < urls.length; start += _posterBatchSize) {
      if (!isCurrent()) return;
      final batch = urls.skip(start).take(_posterBatchSize).toList();
      final Map<String, String> posters;
      try {
        final images = await fetchPosters(source: source, urls: batch);
        posters = Map.fromIterables(batch, images)
          ..removeWhere((_, image) => image.isEmpty);
      } catch (_) {
        continue;
      }
      if (posters.isEmpty) continue;
      entry.hits = _withPosters(entry.hits, posters);
      if (isCurrent()) setState(() => run.hits = entry.hits);
    }
  }

  List<SearchHit> _withPosters(
    List<SearchHit> hits,
    Map<String, String> posters,
  ) => [
    for (final hit in hits)
      if (hit.image.isEmpty && posters.containsKey(hit.url))
        SearchHit(
          source: hit.source,
          title: hit.title,
          url: hit.url,
          image: posters[hit.url]!,
          kind: hit.kind,
          year: hit.year,
          genres: hit.genres,
        )
      else
        hit,
  ];

  /// Of the year and the genre chosen.
  bool _ofValues(SearchHit hit) =>
      (_yearFilter.isEmpty || hit.year == _yearFilter) &&
      (_genreFilter.isEmpty || hit.genres.contains(_genreFilter));

  List<SearchHit> _visibleResults() {
    final filtered = _hits
        .where((hit) => _typeFilter == 'all' || hit.kind == _typeFilter)
        .where(_ofValues)
        .toList();
    const kindOrder = {'movie': 0, 'series': 1, 'anime': 2};
    final indexed = filtered.asMap().entries.toList();
    final ranks = {
      for (final source in _searchSources) source: _sourceRank(source),
    };
    final matches = {
      // Among the others, a title typed with a mistake comes first.
      for (final hit in filtered)
        hit.title: switch (titleMatchRank(_query, hit.title)) {
          3 when !looksMistyped(_query, seriesName(hit.title)) => 4,
          final rank => rank,
        },
    };
    indexed.sort((left, right) {
      final byTitle = matches[left.value.title]!.compareTo(
        matches[right.value.title]!,
      );
      if (byTitle != 0) return byTitle;
      final bySource = ranks[left.value.source]!.compareTo(
        ranks[right.value.source]!,
      );
      if (bySource != 0) return bySource;
      final byKind = (kindOrder[left.value.kind] ?? 9).compareTo(
        kindOrder[right.value.kind] ?? 9,
      );
      return byKind != 0 ? byKind : left.key.compareTo(right.key);
    });
    return indexed.map((entry) => entry.value).toList();
  }

  @override
  Widget build(BuildContext context) {
    final visible = _visibleResults();
    final groups = groupHits(visible);
    // One title on several sources counts once.
    final kinds = <String, int>{};
    for (final group in groupHits(_hits.where(_ofValues).toList())) {
      for (final kind in ['all', group.first.kind]) {
        kinds[kind] = (kinds[kind] ?? 0) + 1;
      }
    }
    final meant = _correction(visible);
    final hasHits = _hits.isNotEmpty;
    final loading = _loading;
    final runs = _activeRuns.toList();
    final allFailed = runs.isNotEmpty && runs.every((run) => run.error != null);
    final hianime = _runs['HiAnime'];
    return SafeArea(
      child: LayoutBuilder(
        builder: (context, constraints) {
          final side = constraints.maxWidth < 600 ? 16.0 : 32.0;
          final width = constraints.maxWidth - side * 2;
          return SmoothScroll(
            builder: (context, controller) => CustomScrollView(
              controller: controller,
              slivers: [
                SliverPadding(
                  padding: EdgeInsets.fromLTRB(side, 34, side, 0),
                  sliver: SliverToBoxAdapter(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        PageHeader(
                          title: tr('Recherche'),
                          subtitle: tr('Films, séries et animes'),
                        ),
                        TextField(
                          controller: _controller,
                          focusNode: _field,
                          onSubmitted: (_) => _submit(),
                          onChanged: _onChanged,
                          autofocus: _lastQuery.isEmpty && !isPhone,
                          textInputAction: TextInputAction.search,
                          decoration: InputDecoration(
                            hintText: tr('Un film, une série, un anime…'),
                            prefixIcon: const Icon(Icons.search_rounded),
                            suffixIcon: Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                ListenableBuilder(
                                  listenable: _controller,
                                  builder: (context, _) =>
                                      _controller.text.isEmpty
                                      ? const SizedBox()
                                      : IconButton(
                                          tooltip: tr('Effacer'),
                                          onPressed: _clear,
                                          icon: const Icon(Icons.close_rounded),
                                        ),
                                ),
                                IconButton(
                                  tooltip: tr('Choisir les sources'),
                                  onPressed: () => setState(
                                    () => _showSources = !_showSources,
                                  ),
                                  icon: Icon(
                                    Icons.tune_rounded,
                                    color: _showSources ? Look.accent : null,
                                  ),
                                ),
                              ],
                            ),
                          ),
                        ),
                        if (_showSources || _selectedSources.isEmpty) ...[
                          const SizedBox(height: 16),
                          Row(
                            children: [
                              Icon(
                                Icons.auto_awesome_rounded,
                                size: 15,
                                color: Look.accent,
                              ),
                              const SizedBox(width: 6),
                              Expanded(
                                child: Text(
                                  _animeMode
                                      ? tr('Recommandé pour les animes : {0}', [
                                          _recommendedSources.first,
                                        ])
                                      : _language == 'fr'
                                      ? tr('Recommandé en français : {0}', [
                                          _recommendedSources.first,
                                        ])
                                      : tr('Recommandé en VO : {0}', [
                                          _recommendedSources.first,
                                        ]),
                                  style: Theme.of(context).textTheme.labelMedium
                                      ?.copyWith(color: Look.accent),
                                ),
                              ),
                              TextButton(
                                style: TextButton.styleFrom(
                                  visualDensity: VisualDensity.compact,
                                  padding: const EdgeInsets.symmetric(
                                    horizontal: 10,
                                  ),
                                  minimumSize: const Size(0, 32),
                                  tapTargetSize:
                                      MaterialTapTargetSize.shrinkWrap,
                                ),
                                onPressed: () => _setAllSources(
                                  _selectedSources.length !=
                                      _searchSources.length,
                                ),
                                child: Text(
                                  _selectedSources.length ==
                                          _searchSources.length
                                      ? tr('Aucun')
                                      : tr('Tout'),
                                ),
                              ),
                            ],
                          ),
                          const SizedBox(height: 6),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            children: [
                              for (final source in _recommendedSources)
                                FilterChip(
                                  label: Text(source),
                                  selected: _selectedSources.contains(source),
                                  onSelected: (selected) =>
                                      _toggleSource(source, selected),
                                ),
                            ],
                          ),
                          const SizedBox(height: 6),
                          Text(
                            tr(
                              'Seuls les fournisseurs cochés sont interrogés.',
                            ),
                            style: Theme.of(context).textTheme.labelSmall
                                ?.copyWith(color: AppColors.muted),
                          ),
                        ],
                        if (_suggestions.isNotEmpty) ...[
                          const SizedBox(height: 12),
                          _titles(_suggestions),
                        ],
                        if (meant != null) ...[
                          const SizedBox(height: 16),
                          Wrap(
                            spacing: 10,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: [
                              Text(tr('Tu voulais peut-être dire')),
                              _titles([meant], meant: true),
                            ],
                          ),
                        ],
                        if (_query.isEmpty && _recent.isNotEmpty) ...[
                          const SizedBox(height: 18),
                          Row(
                            children: [
                              Expanded(
                                child: Text(
                                  tr('Recherches récentes'),
                                  style: Theme.of(context)
                                      .textTheme
                                      .labelMedium,
                                ),
                              ),
                              TextButton(
                                onPressed: () => _forget(''),
                                child: Text(tr('Tout effacer')),
                              ),
                            ],
                          ),
                          const SizedBox(height: 8),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            children: [
                              for (final query in _recent.take(8))
                                InputChip(
                                  avatar: const Icon(
                                    Icons.history_rounded,
                                    size: 16,
                                    color: AppColors.muted,
                                  ),
                                  label: Text(query),
                                  onPressed: () => _use(query),
                                  deleteButtonTooltipMessage: tr('Effacer'),
                                  onDeleted: () => _forget(query),
                                ),
                            ],
                          ),
                        ],
                        if (loading && hasHits)
                          Padding(
                            padding: EdgeInsets.only(top: 14),
                            child: LinearProgressIndicator(
                              minHeight: 2,
                              color: Look.accent,
                              backgroundColor: Look.surfaceAlt,
                            ),
                          ),
                        // Technical details only on demand: a source without
                        // the title, or at rest, is not the viewer's problem.
                        if (_query.isNotEmpty && _showSources) ...[
                          const SizedBox(height: 18),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            children: [
                              for (final source in _recommendedSources)
                                if (_selectedSources.contains(source) &&
                                    _runs[source] != null)
                                  _ProviderStatus(
                                    source: source,
                                    run: _runs[source]!,
                                    onRetry: () =>
                                        _runSource(source, _requestId),
                                  ),
                            ],
                          ),
                        ],
                        const SizedBox(height: 28),
                        if (_query.isNotEmpty && !hasHits && loading)
                          _Searching(query: _query, width: width)
                        else if (!hasHits && allFailed)
                          EmptyState(
                            icon: Icons.cloud_off_rounded,
                            title: tr('Le moteur n’a pas répondu'),
                            message: runs.first.error!,
                            action: FilledButton.icon(
                              onPressed: _submit,
                              icon: const Icon(Icons.refresh_rounded, size: 18),
                              label: Text(tr('Réessayer')),
                            ),
                          )
                        else if (_query.isEmpty && suggestedSections.isNotEmpty)
                          for (final section in suggestedSections.take(3))
                            Rail(
                              title: tr(section.title),
                              gutter: 0,
                              itemCount: section.items.length,
                              itemBuilder: (context, index) {
                                final card = section.items[index];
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
                            )
                        else if (_query.isEmpty)
                          EmptyState(
                            icon: Icons.travel_explore_rounded,
                            title: tr('Que veux-tu regarder ?'),
                            message: tr(
                              'Tape un titre : les résultats arrivent pendant que tu écris.',
                            ),
                          )
                        else if (!hasHits && _selectedSources.isNotEmpty)
                          EmptyState(
                            icon: Icons.search_off_rounded,
                            title: tr('Aucun résultat'),
                            message: tr(
                              'Rien trouvé pour « {0} ». Vérifie l’orthographe ou essaie un titre plus court.',
                              [_query],
                            ),
                          )
                        else ...[
                          Text.rich(
                            TextSpan(
                              text:
                                  '${trCount(groups.length, '{0} résultat pour « {1} »', '{0} résultats pour « {1} »', [_query])}${_typeFilter == 'all' ? '' : ' · ${_kindLabel(_typeFilter)}'}',
                              children: [
                                if (visible.isNotEmpty)
                                  TextSpan(
                                    text:
                                        '   ${trCount({for (final hit in visible) hit.source}.length, 'sur {0} source', 'sur {0} sources')}',
                                    style: Theme.of(context)
                                        .textTheme
                                        .labelMedium,
                                  ),
                              ],
                            ),
                            style: Theme.of(context).textTheme.titleMedium,
                          ),
                          const SizedBox(height: 14),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: [
                              for (final option in [
                                ('all', tr('Tous')),
                                ('movie', tr('Films')),
                                ('series', tr('Séries')),
                                ('anime', tr('Animes')),
                              ])
                                ChoiceChip(
                                  label: Text(
                                    '${option.$2} (${kinds[option.$1] ?? 0})',
                                  ),
                                  selected: _typeFilter == option.$1,
                                  onSelected: (_) {
                                    setState(() => _typeFilter = option.$1);
                                  },
                                ),
                              ..._valueFilters(),
                              if (_filtered)
                                TextButton.icon(
                                  onPressed: _dropFilters,
                                  icon: const Icon(
                                    Icons.filter_alt_off_rounded,
                                    size: 18,
                                  ),
                                  label: Text(tr('Effacer les filtres')),
                                ),
                              ViewSwitch(
                                grid: !prefs.searchList,
                                onChanged: (grid) async {
                                  await prefs.set(
                                    'search.list',
                                    !grid,
                                    quietly: true,
                                  );
                                  if (mounted) setState(() {});
                                },
                              ),
                            ],
                          ),
                          const SizedBox(height: 18),
                          if (visible.isEmpty)
                            EmptyState(
                              icon: Icons.filter_alt_off_rounded,
                              title: _selectedSources.isEmpty
                                  ? tr('Aucun fournisseur sélectionné')
                                  : tr('Aucun résultat avec ces filtres'),
                              message: _selectedSources.isEmpty
                                  ? tr(
                                      'Sélectionne au moins un fournisseur pour afficher les résultats.',
                                    )
                                  : tr(
                                      'Change le type, l’année ou le genre choisi au-dessus.',
                                    ),
                              action: _selectedSources.isEmpty
                                  ? null
                                  : FilledButton.icon(
                                      onPressed: _dropFilters,
                                      icon: const Icon(
                                        Icons.filter_alt_off_rounded,
                                        size: 18,
                                      ),
                                      label: Text(tr('Effacer les filtres')),
                                    ),
                            ),
                        ],
                      ],
                    ),
                  ),
                ),
                if (hasHits && visible.isNotEmpty)
                  SliverPadding(
                    padding: EdgeInsets.symmetric(horizontal: side),
                    sliver: prefs.searchList
                        ? SliverColumns(
                            itemCount: groups.length,
                            minWidth: 420,
                            spacing: 24,
                            runSpacing: 6,
                            itemBuilder: (context, index) => _SearchResultCard(
                              key: ValueKey(
                                '${groups[index].first.source}|'
                                '${groups[index].first.url}',
                              ),
                              hit: groups[index].first,
                              others: groups[index].skip(1).toList(),
                              typed: _query,
                              line: true,
                            ),
                          )
                        : _ResultGrid(
                            results: groups,
                            width: width,
                            typed: _query,
                          ),
                  ),
                if (hasHits &&
                    hianime != null &&
                    _selectedSources.contains('HiAnime') &&
                    hianime.hits.isNotEmpty &&
                    !hianime.full &&
                    (_typeFilter == 'all' || _typeFilter == 'anime'))
                  SliverToBoxAdapter(
                    child: Center(
                      child: Padding(
                        padding: const EdgeInsets.only(top: 24),
                        child: OutlinedButton.icon(
                          onPressed: hianime.loading
                              ? null
                              : () => _runSource(
                                  'HiAnime',
                                  _requestId,
                                  full: true,
                                ),
                          icon: const Icon(Icons.expand_more_rounded, size: 18),
                          label: Text(tr('Plus de résultats')),
                        ),
                      ),
                    ),
                  ),
                const SliverToBoxAdapter(child: SizedBox(height: 48)),
              ],
            ),
          );
        },
      ),
    );
  }
}

/// Progress of one provider: running, result count and time, or retry.
class _ProviderStatus extends StatelessWidget {
  const _ProviderStatus({
    required this.source,
    required this.run,
    required this.onRetry,
  });

  final String source;
  final _ProviderRun run;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    final failed = !run.loading && run.error != null;
    final spent = (run.elapsed.inMilliseconds / 1000).toStringAsFixed(1);
    final seconds = interfaceLanguage.value == 'en'
        ? spent
        : spent.replaceAll('.', ',');
    final count = run.hits.length;
    final text = run.loading
        ? tr('{0} · en cours…', [source])
        : failed
        ? tr('{0} · échec, réessayer', [source])
        : '${tr(count > 1 ? '{0} · {1} résultats' : '{0} · {1} résultat', [source, count])}${run.elapsed == Duration.zero ? '' : ' · $seconds s'}';
    final chip = Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
      decoration: BoxDecoration(
        color: Look.surface,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(
          color: failed ? AppColors.error : AppColors.borderSoft,
        ),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (run.loading)
            const SizedBox(
              width: 12,
              height: 12,
              child: CircularProgressIndicator(strokeWidth: 2),
            )
          else
            Icon(
              failed ? Icons.refresh_rounded : Icons.check_rounded,
              size: 14,
              color: failed ? AppColors.error : AppColors.success,
            ),
          const SizedBox(width: 7),
          Text(text, style: Theme.of(context).textTheme.labelMedium),
        ],
      ),
    );
    if (!failed) return chip;
    return Tooltip(
      message: run.error!,
      child: InkWell(
        borderRadius: BorderRadius.circular(10),
        onTap: onRetry,
        child: chip,
      ),
    );
  }
}

/// The shape of the results, at the place where they will be.
class _Searching extends StatelessWidget {
  const _Searching({required this.query, required this.width});

  final String query;
  final double width;

  @override
  Widget build(BuildContext context) {
    final columns = _ResultGrid.columnsFor(width);
    final poster = ((width - (columns - 1) * 16) / columns).floorToDouble();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            SizedBox.square(
              dimension: 16,
              child: CircularProgressIndicator(
                strokeWidth: 2,
                color: Look.accent,
              ),
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Text(
                tr('Recherche de « {0} » sur les sources…', [query]),
                style: Theme.of(context).textTheme.bodyMedium
                    ?.copyWith(color: AppColors.muted),
              ),
            ),
          ],
        ),
        const SizedBox(height: 22),
        if (prefs.searchList)
          const GhostLines()
        else
          Ghosts(
            child: Wrap(
              spacing: 16,
              runSpacing: 60,
              children: [
                for (var index = 0; index < columns * 2; index++)
                  GhostBlock(width: poster, height: poster * 1.5),
              ],
            ),
          ),
      ],
    );
  }
}

/// Only builds (and downloads the posters of) the cards near the viewport.
class _ResultGrid extends StatelessWidget {
  const _ResultGrid({
    required this.results,
    required this.width,
    required this.typed,
  });

  final String typed;

  final List<List<SearchHit>> results;
  final double width;

  static int columnsFor(double width) {
    final size = prefs.posters;
    final usual = width >= 780
        ? 4
        : width >= 560
        ? 3
        : 2;
    return width >= 1000
        ? (width / (190 * size)).floor()
        : (size < 1
                  ? usual + 1
                  : size > 1
                  ? usual - 1
                  : usual)
              .clamp(2, 5);
  }

  @override
  Widget build(BuildContext context) {
    final columns = columnsFor(width);
    final cardWidth = (width - (columns - 1) * 16) / columns;
    final textHeight = MediaQuery.textScalerOf(context).scale(46);
    return SliverGrid.builder(
      gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(
        crossAxisCount: columns,
        crossAxisSpacing: 16,
        mainAxisSpacing: 14,
        mainAxisExtent: cardWidth * 1.5 + textHeight,
      ),
      itemCount: results.length,
      itemBuilder: (context, index) {
        final group = results[index];
        final hit = group.first;
        return _SearchResultCard(
          key: ValueKey('${hit.source}|${hit.url}'),
          hit: hit,
          others: group.skip(1).toList(),
          typed: typed,
        );
      },
    );
  }
}

class _SearchResultCard extends StatelessWidget {
  const _SearchResultCard({
    super.key,
    required this.hit,
    this.others = const [],
    this.typed = '',
    this.line = false,
  });

  final String typed;

  /// On a line rather than a poster.
  final bool line;
  final SearchHit hit;

  /// The same title elsewhere.
  final List<SearchHit> others;

  Future<void> _choose(BuildContext context) async {
    final chosen = await showModalBottomSheet<SearchHit>(
      context: context,
      backgroundColor: Look.surface,
      showDragHandle: true,
      builder: (context) => SafeArea(
        child: ListView(
          shrinkWrap: true,
          children: [
            for (final each in [hit, ...others])
              ListTile(
                leading: Icon(_sourceIcon(each.source)),
                title: Text(each.source),
                subtitle: Text(each.title),
                onTap: () => Navigator.pop(context, each),
              ),
          ],
        ),
      ),
    );
    if (chosen != null && context.mounted) _openDetail(context, chosen);
  }

  @override
  Widget build(BuildContext context) {
    final image = [hit, ...others]
        .map((each) => each.image)
        .firstWhere((i) => i.isNotEmpty, orElse: () => '');
    final about = [
      _kindLabel(hit.kind),
      ...[
        hit,
        ...others,
      ].map((each) => each.year).where((y) => y.isNotEmpty).take(1),
    ].join(', ');
    final versions = others.isEmpty
        ? null
        : TextButton(
            onPressed: () => _choose(context),
            style: TextButton.styleFrom(
              backgroundColor: line ? null : const Color(0xD90B0B0F),
              foregroundColor: AppColors.text,
              padding: const EdgeInsets.symmetric(horizontal: 10),
              minimumSize: const Size(0, 32),
            ),
            child: Text(tr('{0} versions', [others.length + 1])),
          );
    if (line) {
      return ListTile(
        contentPadding: const EdgeInsets.symmetric(vertical: 4, horizontal: 8),
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(12)),
        leading: ClipRRect(
          borderRadius: BorderRadius.circular(8),
          child: SizedBox(
            width: 44,
            height: 66,
            child: PosterImage(
              image: image,
              title: hit.title,
              icon: _sourceIcon(hit.source),
              decodeWidth: 132,
            ),
          ),
        ),
        minTileHeight: 78,
        title: Text.rich(
          highlighted(hit.title, typed),
          maxLines: 2,
          overflow: TextOverflow.ellipsis,
        ),
        subtitle: Text(about, style: const TextStyle(color: AppColors.muted)),
        trailing: versions,
        onTap: () => _openDetail(context, hit),
      );
    }
    final card = PosterCard(
      image: image,
      title: hit.title,
      kind: hit.kind,
      typed: typed,
      subtitle: about,
      icon: _sourceIcon(hit.source),
      onTap: () => _openDetail(context, hit),
    );
    if (versions == null) return card;
    return Stack(
      fit: StackFit.expand,
      children: [
        card,
        Positioned(top: 6, right: 6, child: versions),
      ],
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
  'movie' => tr('Film'),
  'series' => tr('Série'),
  'anime' => tr('Anime'),
  'live' => tr('Live'),
  _ => kind,
};

IconData _sourceIcon(String source) {
  return switch (source) {
    'Anime-Sama' => Icons.auto_awesome_rounded,
    'French-Stream' => Icons.movie_filter_rounded,
    'Coflix' => Icons.theaters_rounded,
    'GoldenMS' => Icons.star_rounded,
    _ => Icons.play_circle_outline_rounded,
  };
}
