import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../design/smooth_scroll.dart';
import '../../core/clock.dart';
import '../../core/device.dart';
import '../../core/i18n.dart';
import '../../core/prefs.dart';
import '../../core/shelf.dart';
import '../../core/releases.dart';
import '../../core/shown.dart';
import '../../core/titles.dart';
import '../../src/rust/api/releases.dart';
import '../../core/error_text.dart';
import '../../core/history_actions.dart';
import '../../design/poster.dart';
import '../../design/rail.dart';
import '../../design/columns.dart';
import '../../design/tokens.dart';
import '../../design/touches.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/state.dart';

class LibraryPage extends StatefulWidget {
  const LibraryPage({super.key});

  @override
  State<LibraryPage> createState() => _LibraryPageState();
}

class _LibraryPageState extends State<LibraryPage> with ShownAware {
  List<HistoryEntry> _history = const [];
  List<FollowedSeries> _followed = const [];
  List<Release> _releases = const [];
  bool _loading = true;

  /// Of the history and of the list: one may fail without the other.
  String? _error;

  static const _step = 60;
  int _shown = _step;
  final _search = TextEditingController();

  /// 'recent', 'title' or 'unfinished', the one of the last time.
  String _kept = prefs.historyOrder;

  /// Its buttons are only there for a history of some length: without them,
  /// nothing must be hidden.
  String get _order =>
      _history.length > 6 && _kept.isNotEmpty ? _kept : 'recent';

  void _show(String order) {
    setState(() {
      _kept = order;
      _shown = _step;
    });
    unawaited(prefs.set('library.order', order, quietly: true));
  }

  @override
  void dispose() {
    _search.dispose();
    super.dispose();
  }

  List<HistoryEntry> get _sorted {
    final wanted = plain(_search.text).trim();
    final found = _history
        .where((entry) => plain(entry.seriesTitle).contains(wanted))
        .where((entry) => _order != 'unfinished' || !entry.watched)
        .toList();
    if (_order == 'title') {
      found.sort(
        (a, b) => plain(a.seriesTitle).compareTo(plain(b.seriesTitle)),
      );
    }
    return found;
  }

  /// Today, yesterday… in the order of the history only; one part without a
  /// name otherwise.
  List<(String, List<HistoryEntry>)> _byDay(List<HistoryEntry> entries) {
    if (_order == 'title') return [('', entries)];
    final now = DateTime.now();
    final parts = <String, List<HistoryEntry>>{};
    for (final entry in entries) {
      final part = dayPart(DateTime.tryParse(entry.lastWatched), now);
      parts.putIfAbsent(part, () => []).add(entry);
    }
    if (parts.length == 1 && parts.containsKey('before')) {
      return [('', entries)];
    }
    return [for (final MapEntry(:key, :value) in parts.entries) (key, value)];
  }

  Widget _historyGrid(List<HistoryEntry> entries) => LayoutBuilder(
    builder: (context, constraints) {
      final columns = (constraints.maxWidth / (Rail.posterWidth(context) + 14))
          .floor()
          .clamp(2, 12);
      final width = (constraints.maxWidth - (columns - 1) * 14) / columns;
      return Wrap(
        spacing: 14,
        runSpacing: 14,
        children: [
          for (final entry in entries)
            SizedBox(
              // The last of a line must not be pushed by a rounding.
              width: width.floorToDouble(),
              height: width * 1.5 + PosterCard.textHeight(context),
              child: PosterCard(
                image: entry.image,
                title: entry.seriesTitle,
                subtitle: isFilm(entry)
                    ? tr('Film')
                    : trName(entry.episodeTitle),
                icon: Icons.play_circle_outline_rounded,
                watched: entry.watched,
                progress: entry.duration > 0
                    ? (entry.position / entry.duration).clamp(0.0, 1.0)
                    : 0,
                onTap: () => _resume(entry),
                onTitle: () => _openPage(entry),
                onMenu: () => unawaited(
                  showHistoryMenu(context, entry, () {
                    if (mounted) unawaited(_load());
                  }),
                ),
              ),
            ),
        ],
      );
    },
  );

  @override
  void onShown() => _load();

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    setState(() {
      // Refresh in place: no spinner over a list already on screen.
      _loading = _history.isEmpty && _followed.isEmpty;
      _error = null;
    });
    Object? failure;
    Future<List<T>?> read<T>(Future<List<T>> Function() ask) async {
      try {
        return await ask().timeout(const Duration(seconds: 10));
      } catch (error) {
        failure ??= error;
        return null;
      }
    }

    final (history, followed) = await (
      read(() => continueWatching(limit: 2000)),
      read(followedSeries),
    ).wait;
    var fresh = _releases;
    try {
      fresh = releases();
    } catch (_) {
      // Only a rail.
    }
    if (!mounted) return;
    setState(() {
      _history = history ?? _history;
      _followed = followed ?? _followed;
      _releases = fresh;
      _loading = false;
      _error = failure == null ? null : errorText(failure!);
    });
    unawaited(shelf.load());
    // Shown now: the badge of the menu has done its work.
    unawaited(releasesSeen());
  }

  Future<void> _resume(HistoryEntry entry) async {
    await resumeHistoryEntry(context, entry);
    if (mounted) await _load();
  }

  Future<void> _openPage(HistoryEntry entry) async {
    await openHistoryPage(context, entry);
    if (mounted) await _load();
  }

  Future<void> _openFollowed(FollowedSeries entry) async {
    await openFollowedSeries(context, entry);
    if (mounted) await _load();
  }

  Future<void> _deleteHistory(HistoryEntry entry) =>
      forgetHistoryEntry(context, entry, () {
        if (mounted) unawaited(_load());
      });

  /// Swept away: it leaves the page at once, and comes back with "Annuler".
  Future<void> _sweep(HistoryEntry entry) async {
    setState(
      () => _history = [
        for (final one in _history)
          if (one != entry) one,
      ],
    );
    final deleted = _deleteHistory(entry);
    // The line is gone from the page before the list is read again: one that
    // could not be deleted then comes back as a new line.
    await WidgetsBinding.instance.endOfFrame;
    await deleted;
    if (mounted) await _load();
  }

  Future<void> _follow(FollowedSeries entry, bool followed) => setFollowed(
    provider: entry.source,
    seriesTitle: entry.title,
    seriesUrl: entry.seriesUrl,
    seasonUrl: entry.seasonUrl,
    image: entry.image,
    kind: entry.kind,
    followed: followed,
  );

  Future<void> _unfollow(FollowedSeries entry) async {
    final messenger = ScaffoldMessenger.of(context);
    try {
      await _follow(entry, false);
      if (mounted) unawaited(_load());
      messenger
        ..hideCurrentSnackBar()
        ..showSnackBar(
          SnackBar(
            persist: false,
            duration: const Duration(seconds: 7),
            content: Text(tr('« {0} » retiré de ta liste.', [entry.title])),
            action: SnackBarAction(
              label: tr('Annuler'),
              onPressed: () async {
                try {
                  await _follow(entry, true);
                } catch (_) {
                  // Its page can put it back.
                }
                if (mounted) unawaited(_load());
              },
            ),
          ),
        );
    } catch (error) {
      messenger.showSnackBar(SnackBar(content: Text(errorText(error))));
    }
  }

  Widget _followedRail(String title, List<FollowedSeries> entries) => Rail(
    title: title,
    note: '${entries.length}',
    gutter: 0,
    itemCount: entries.length,
    itemBuilder: (context, index) => PosterCard(
      image: entries[index].image,
      title: entries[index].title,
      subtitle: trName(entries[index].lastEpisodeTitle),
      icon: entries[index].kind == 'movie'
          ? Icons.movie_rounded
          : Icons.tv_rounded,
      onTap: () => _openFollowed(entries[index]),
      onMenu: () => _followedMenu(entries[index]),
    ),
  );

  Future<void> _followedMenu(FollowedSeries entry) async {
    final chosen = await showModalBottomSheet<String>(
      context: context,
      backgroundColor: Look.surface,
      showDragHandle: true,
      builder: (sheet) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            ListTile(
              autofocus: true,
              leading: const Icon(Icons.info_outline_rounded),
              title: Text(tr('Voir la fiche')),
              onTap: () => Navigator.pop(sheet, 'page'),
            ),
            ListTile(
              leading: const Icon(Icons.bookmark_remove_outlined),
              title: Text(tr('Retirer de ma liste')),
              onTap: () => Navigator.pop(sheet, 'remove'),
            ),
          ],
        ),
      ),
    );
    if (!mounted) return;
    if (chosen == 'page') await _openFollowed(entry);
    if (chosen == 'remove') await _unfollow(entry);
  }

  @override
  Widget build(BuildContext context) {
    final sorted = _sorted;
    return SafeArea(
      child: RefreshIndicator(
        color: Look.accent,
        backgroundColor: Look.surface,
        onRefresh: _load,
        child: PageScroll(
          padding: pagePadding(context, top: 34),
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(minWidth: double.infinity),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  PageHeader(
                    title: tr('Ma liste'),
                    subtitle: tr('Reprendre, suivre et retrouver'),
                    trailing: OutlinedButton.icon(
                      onPressed: () => context.go('/stats'),
                      icon: const Icon(Icons.insights_rounded, size: 18),
                      label: Text(tr('Statistiques')),
                    ),
                  ),
                  if (_loading)
                    const GhostLines()
                  else if (_error != null &&
                      _history.isEmpty &&
                      _followed.isEmpty)
                    EmptyState(
                      icon: Icons.cloud_off_rounded,
                      title: tr('Liste indisponible'),
                      message: _error!,
                      action: FilledButton.icon(
                        onPressed: _load,
                        icon: const Icon(Icons.refresh_rounded, size: 18),
                        label: Text(tr('Réessayer')),
                      ),
                    )
                  else if (_history.isEmpty && _followed.isEmpty)
                    EmptyState(
                      icon: Icons.bookmark_add_outlined,
                      title: tr('Ta liste est encore vide'),
                      message: tr(
                        'Tes titres suivis et tes lectures en cours apparaîtront ici.',
                      ),
                      action: FilledButton.icon(
                        onPressed: () => context.go('/search'),
                        icon: const Icon(Icons.search_rounded, size: 18),
                        label: Text(tr('Trouver un film ou une série')),
                      ),
                    )
                  else ...[
                    if (_releases.isNotEmpty)
                      Rail(
                        title: tr('Nouveautés de tes séries'),
                        gutter: 0,
                        onMore: () => context.go('/notifications'),
                        itemCount: _releases.length,
                        itemBuilder: (context, index) {
                          final release = _releases[index];
                          return PosterCard(
                            image: release.image,
                            title: release.title,
                            subtitle: releaseLabel(release),
                            icon: Icons.fiber_new_rounded,
                            onTap: () => context.push(releasePage(release)),
                          );
                        },
                      ),
                    if (_error != null)
                      Padding(
                        padding: const EdgeInsets.only(bottom: 16),
                        child: Text(
                          _error!,
                          style: const TextStyle(color: AppColors.warning),
                        ),
                      ),
                    for (final (title, films) in [
                      (tr('Séries suivies'), false),
                      (tr('Films à voir'), true),
                    ])
                      if (_followed
                              .where((one) => (one.kind == 'movie') == films)
                              .toList()
                          case final entries when entries.isNotEmpty)
                        _followedRail(title, entries),
                    if (_history.isNotEmpty) ...[
                      SectionHeader(
                        title: tr('Historique'),
                        subtitle: trCount(
                          sorted.length,
                          '{0} titre',
                          '{0} titres',
                        ),
                      ),
                      if (_history.length > 6) ...[
                        TextField(
                          controller: _search,
                          onChanged: (_) => setState(() => _shown = _step),
                          decoration: InputDecoration(
                            hintText: tr('Chercher dans l’historique'),
                            prefixIcon: const Icon(Icons.search_rounded),
                            suffixIcon: _search.text.isEmpty
                                ? null
                                : IconButton(
                                    tooltip: tr('Effacer'),
                                    onPressed: () => setState(_search.clear),
                                    icon: const Icon(Icons.close_rounded),
                                  ),
                          ),
                        ),
                        const SizedBox(height: 12),
                        Wrap(
                          spacing: 8,
                          runSpacing: 8,
                          crossAxisAlignment: WrapCrossAlignment.center,
                          children: [
                            for (final (value, label) in [
                              ('recent', tr('Récents')),
                              ('title', tr('De A à Z')),
                              ('unfinished', tr('Non terminés')),
                            ])
                              ChoiceChip(
                                label: Text(label),
                                showCheckmark: false,
                                selected: _order == value,
                                onSelected: (_) => _show(value),
                              ),
                            ViewSwitch(
                              grid: prefs.historyGrid,
                              onChanged: (grid) async {
                                await prefs.set(
                                  'library.grid',
                                  grid,
                                  quietly: true,
                                );
                                if (mounted) setState(() {});
                              },
                            ),
                          ],
                        ),
                        const SizedBox(height: 14),
                      ],
                      if (sorted.isEmpty)
                        EmptyState(
                          icon: Icons.search_off_rounded,
                          title: tr('Aucun résultat'),
                          message: _search.text.trim().isEmpty
                              ? tr('Tout ce que tu as commencé est terminé.')
                              : tr('Rien dans l’historique pour « {0} ».', [
                                  _search.text.trim(),
                                ]),
                          action: OutlinedButton.icon(
                            onPressed: () {
                              _search.clear();
                              _show('recent');
                            },
                            icon: const Icon(Icons.history_rounded, size: 18),
                            label: Text(tr('Voir tout l’historique')),
                          ),
                        ),
                      for (final (part, entries) in _byDay(
                        sorted.take(_shown).toList(),
                      )) ...[
                        if (part.isNotEmpty)
                          Padding(
                            padding: const EdgeInsets.only(top: 8, bottom: 6),
                            child: Text(
                              dayPartLabel(part),
                              style: Theme.of(context).textTheme.titleSmall
                                  ?.copyWith(color: Look.accent),
                            ),
                          ),
                        if (prefs.historyGrid && _history.length > 6)
                          _historyGrid(entries)
                        else
                          ColumnsLayout(
                            children: [
                              for (final entry in entries)
                                SweepAway(
                                  key: ValueKey(
                                    '${entry.source}|${entry.seriesTitle}',
                                  ),
                                  onSwept: isPhone && !isTv
                                      ? () => unawaited(_sweep(entry))
                                      : null,
                                  child: _HistoryTile(
                                    entry: entry,
                                    // No day above says it.
                                    alone: part.isEmpty,
                                    onTap: () => _resume(entry),
                                    onDetails: () => _openPage(entry),
                                    onDelete: () => _deleteHistory(entry),
                                  ),
                                ),
                            ],
                          ),
                      ],
                      // Shown as it is asked for: a long history stays light.
                      if (sorted.length > _shown)
                        Center(
                          child: Padding(
                            padding: const EdgeInsets.only(top: 12),
                            child: OutlinedButton(
                              onPressed: () => setState(() => _shown += _step),
                              child: Text(tr('Afficher la suite')),
                            ),
                          ),
                        ),
                    ],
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

class _HistoryTile extends StatelessWidget {
  const _HistoryTile({
    required this.entry,
    required this.alone,
    required this.onTap,
    required this.onDetails,
    required this.onDelete,
  });

  final HistoryEntry entry;

  /// See [whenLabel].
  final bool alone;
  final VoidCallback onTap;
  final VoidCallback onDetails;
  final VoidCallback onDelete;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final progress = entry.duration > 0
        ? (entry.position / entry.duration).clamp(0.0, 1.0)
        : 0.0;
    final season = entry.seasonTitle == 'Movie' || entry.seasonTitle == 'Film'
        ? tr('Film')
        : entry.seasonTitle;
    final minutes = ((entry.duration - entry.position) / 60).round();
    final facts = [
      whenLabel(
        DateTime.tryParse(entry.lastWatched),
        DateTime.now(),
        alone: alone,
      ),
      if (!entry.watched && entry.position > 0 && minutes > 0)
        tr('Reste {0} min', [minutes]),
    ].where((fact) => fact.isNotEmpty).join(' · ');
    return Material(
      color: Colors.transparent,
      child: InkWell(
        borderRadius: BorderRadius.circular(16),
        onTap: onTap,
        child: Container(
          padding: const EdgeInsets.symmetric(vertical: 8),
          child: Row(
            children: [
              ClipRRect(
                borderRadius: BorderRadius.circular(10),
                child: SizedBox(
                  width: 54,
                  height: 81,
                  child: PosterImage(
                    image: entry.image,
                    title: entry.seriesTitle,
                    icon: Icons.play_circle_outline_rounded,
                  ),
                ),
              ),
              const SizedBox(width: 14),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Tooltip(
                      message: tr('Voir la fiche'),
                      child: InkWell(
                        onTap: onDetails,
                        borderRadius: BorderRadius.circular(6),
                        child: Text(
                          entry.seriesTitle,
                          style: textTheme.titleMedium,
                        ),
                      ),
                    ),
                    const SizedBox(height: 3),
                    Text(
                      [
                        season == 'Film' ? tr('Film') : trName(season),
                        if (season != 'Film' && entry.episodeTitle.isNotEmpty)
                          trName(entry.episodeTitle),
                        if (entry.watched) tr('Terminé'),
                      ].join(', '),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: textTheme.bodyMedium?.copyWith(
                        color: AppColors.muted,
                      ),
                    ),
                    if (facts.isNotEmpty)
                      Padding(
                        padding: const EdgeInsets.only(top: 2),
                        child: Text(
                          facts,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: textTheme.labelMedium,
                        ),
                      ),
                    if (entry.position > 0) ...[
                      const SizedBox(height: 9),
                      LinearProgressIndicator(
                        value: progress,
                        minHeight: 4,
                        color: Look.accent,
                        backgroundColor: Look.surfaceAlt,
                      ),
                    ],
                  ],
                ),
              ),
              const SizedBox(width: 6),
              Icon(Icons.play_arrow_rounded, color: Look.accent),
              IconButton(
                tooltip: tr('Supprimer de l’historique'),
                onPressed: onDelete,
                icon: const Icon(Icons.delete_outline_rounded),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
