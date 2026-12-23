import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../core/i18n.dart';
import '../../core/releases.dart';
import '../../core/shown.dart';
import '../../src/rust/api/releases.dart';
import '../../core/error_text.dart';
import '../../core/history_actions.dart';
import '../../design/poster.dart';
import '../../design/rail.dart';
import '../../design/columns.dart';
import '../../design/tokens.dart';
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
  String? _error;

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
    try {
      final history = await continueWatching(limit: 100)
          .timeout(const Duration(seconds: 10));
      final followed = await followedSeries().timeout(
        const Duration(seconds: 10),
      );
      if (!mounted) return;
      setState(() {
        _history = history;
        _followed = followed;
        _releases = releases();
        _loading = false;
      });
      // Shown now: the badge of the menu has done its work.
      unawaited(releasesSeen());
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _error = errorText(error);
      });
    }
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

  Future<void> _deleteHistory(HistoryEntry entry) async {
    try {
      await removeHistoryEntry(
        provider: entry.source,
        seriesTitle: entry.seriesTitle,
      ).timeout(const Duration(seconds: 10));
      if (mounted) await _load();
    } catch (error) {
      if (!mounted) return;
      ScaffoldMessenger.of(context)
        ..hideCurrentSnackBar()
        ..showSnackBar(
          SnackBar(
            content: Text(
              tr('Suppression impossible : {0}', [errorText(error)]),
            ),
          ),
        );
    }
  }

  @override
  Widget build(BuildContext context) {
    return SafeArea(
      child: RefreshIndicator(
        color: AppColors.accent,
        backgroundColor: AppColors.surface,
        onRefresh: _load,
        child: SingleChildScrollView(
          physics: const AlwaysScrollableScrollPhysics(),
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
                    const Center(
                      child: Padding(
                        padding: EdgeInsets.all(34),
                        child: CircularProgressIndicator(),
                      ),
                    )
                  else if (_error != null)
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
                      title: tr('Votre liste est encore vide'),
                      message: tr(
                        'Tes séries suivies et tes lectures en cours apparaîtront ici.',
                      ),
                    )
                  else ...[
                    if (_releases.isNotEmpty)
                      Rail(
                        title: tr('Nouveautés de tes séries'),
                        gutter: 0,
                        itemCount: _releases.length,
                        itemBuilder: (context, index) {
                          final release = _releases[index];
                          return PosterCard(
                            image: release.image,
                            title: release.title,
                            subtitle: releaseLabel(release),
                            icon: Icons.fiber_new_rounded,
                            onTap: () => context.push(
                              Uri(
                                path: '/detail',
                                queryParameters: {
                                  'source': release.source,
                                  'url': release.url,
                                  'kind': release.source.contains('Anim')
                                      ? 'anime'
                                      : 'series',
                                  'title': release.title,
                                  'image': release.image,
                                  'keep': '1',
                                },
                              ).toString(),
                            ),
                          );
                        },
                      ),
                    if (_followed.isNotEmpty) ...[
                      Rail(
                        title: tr('Séries suivies'),
                        gutter: 0,
                        itemCount: _followed.length,
                        itemBuilder: (context, index) => PosterCard(
                          image: _followed[index].image,
                          title: _followed[index].title,
                          subtitle: trName(_followed[index].lastEpisodeTitle),
                          icon: Icons.tv_rounded,
                          onTap: () => _openFollowed(_followed[index]),
                        ),
                      ),
                    ],
                    if (_history.isNotEmpty) ...[
                      SectionHeader(
                        title: tr('Historique'),
                        subtitle: trCount(
                          _history.length,
                          '{0} titre',
                          '{0} titres',
                        ),
                      ),
                      ColumnsLayout(
                        children: [
                          for (final entry in _history)
                            _HistoryTile(
                              entry: entry,
                              onTap: () => _resume(entry),
                              onDetails: () => _openPage(entry),
                              onDelete: () => _deleteHistory(entry),
                            ),
                        ],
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
    required this.onTap,
    required this.onDetails,
    required this.onDelete,
  });

  final HistoryEntry entry;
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
                    if (entry.position > 0) ...[
                      const SizedBox(height: 9),
                      LinearProgressIndicator(
                        value: progress,
                        minHeight: 4,
                        color: AppColors.accent,
                        backgroundColor: AppColors.surfaceAlt,
                      ),
                    ],
                  ],
                ),
              ),
              const SizedBox(width: 6),
              const Icon(Icons.play_arrow_rounded, color: AppColors.accent),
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
