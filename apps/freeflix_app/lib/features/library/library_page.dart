import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../core/history_actions.dart';
import '../../design/poster.dart';
import '../../design/tokens.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/state.dart';

class LibraryPage extends StatefulWidget {
  const LibraryPage({super.key});

  @override
  State<LibraryPage> createState() => _LibraryPageState();
}

class _LibraryPageState extends State<LibraryPage> {
  List<HistoryEntry> _history = const [];
  List<FollowedSeries> _followed = const [];
  bool _loading = true;
  String? _error;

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
      final history = await continueWatching(limit: 100)
          .timeout(const Duration(seconds: 10));
      final followed = await followedSeries().timeout(
        const Duration(seconds: 10),
      );
      if (!mounted) return;
      setState(() {
        _history = history;
        _followed = followed;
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

  Future<void> _resume(HistoryEntry entry) async {
    await resumeHistoryEntry(context, entry);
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
          SnackBar(content: Text('Suppression impossible : $error')),
        );
    }
  }

  Future<void> _unfollow(FollowedSeries entry) async {
    try {
      await setFollowed(
        provider: entry.source,
        seriesTitle: entry.title,
        seriesUrl: entry.seriesUrl,
        seasonUrl: entry.seasonUrl,
        image: entry.image,
        followed: false,
      ).timeout(const Duration(seconds: 10));
      if (mounted) await _load();
    } catch (error) {
      if (!mounted) return;
      ScaffoldMessenger.of(context)
        ..hideCurrentSnackBar()
        ..showSnackBar(SnackBar(content: Text('Retrait impossible : $error')));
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
          padding: const EdgeInsets.fromLTRB(32, 34, 32, 48),
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 1100),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  PageHeader(
                    title: 'Ma liste',
                    subtitle: 'Reprendre, suivre et retrouver',
                    trailing: OutlinedButton.icon(
                      onPressed: () => context.go('/stats'),
                      icon: const Icon(Icons.insights_rounded, size: 18),
                      label: const Text('Statistiques'),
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
                      title: 'Liste indisponible',
                      message: _error!,
                      action: FilledButton.icon(
                        onPressed: _load,
                        icon: const Icon(Icons.refresh_rounded, size: 18),
                        label: const Text('Réessayer'),
                      ),
                    )
                  else if (_history.isEmpty && _followed.isEmpty)
                    const EmptyState(
                      icon: Icons.bookmark_add_outlined,
                      title: 'Votre liste est encore vide',
                      message: 'Les séries suivies et les lectures en cours du terminal apparaîtront ici.',
                    )
                  else ...[
                    if (_followed.isNotEmpty) ...[
                      SectionHeader(
                        title: 'Séries suivies',
                        subtitle: '${_followed.length} abonnements',
                      ),
                      for (final entry in _followed)
                        Padding(
                          padding: const EdgeInsets.only(bottom: 10),
                          child: _FollowedTile(
                            entry: entry,
                            onTap: () => _openFollowed(entry),
                            onRemove: () => _unfollow(entry),
                          ),
                        ),
                      const SizedBox(height: 24),
                    ],
                    if (_history.isNotEmpty) ...[
                      SectionHeader(
                        title: 'Historique',
                        subtitle: '${_history.length} lectures',
                      ),
                      for (final entry in _history)
                        Padding(
                          padding: const EdgeInsets.only(bottom: 10),
                          child: _HistoryTile(
                            entry: entry,
                            onTap: () => _resume(entry),
                            onDelete: () => _deleteHistory(entry),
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

class _FollowedTile extends StatelessWidget {
  const _FollowedTile({
    required this.entry,
    required this.onTap,
    required this.onRemove,
  });

  final FollowedSeries entry;
  final VoidCallback onTap;
  final VoidCallback onRemove;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Material(
      color: AppColors.surface,
      borderRadius: BorderRadius.circular(16),
      child: InkWell(
        borderRadius: BorderRadius.circular(16),
        onTap: onTap,
        child: Container(
          padding: const EdgeInsets.all(12),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(16),
            border: Border.all(color: AppColors.borderSoft),
          ),
          child: Row(
            children: [
              ClipRRect(
                borderRadius: BorderRadius.circular(10),
                child: SizedBox(
                  width: 54,
                  height: 81,
                  child: PosterImage(
                    image: entry.image,
                    icon: Icons.tv_rounded,
                  ),
                ),
              ),
              const SizedBox(width: 14),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(entry.title, style: textTheme.titleMedium),
                    const SizedBox(height: 4),
                    Text(
                      entry.lastEpisodeTitle.isNotEmpty
                          ? 'Dernier épisode : ${entry.lastEpisodeTitle}'
                          : 'Série suivie',
                      style: textTheme.bodyMedium?.copyWith(
                        color: AppColors.muted,
                      ),
                    ),
                  ],
                ),
              ),
              IconButton(
                tooltip: 'Ne plus suivre',
                onPressed: onRemove,
                icon: const Icon(Icons.bookmark_remove_outlined),
              ),
            ],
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
    required this.onDelete,
  });

  final HistoryEntry entry;
  final VoidCallback onTap;
  final VoidCallback onDelete;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final progress = entry.duration > 0
        ? (entry.position / entry.duration).clamp(0.0, 1.0)
        : 0.0;
    final season = entry.seasonTitle == 'Movie' || entry.seasonTitle == 'Film'
        ? 'Film'
        : entry.seasonTitle;
    return Material(
      color: AppColors.surface,
      borderRadius: BorderRadius.circular(16),
      child: InkWell(
        borderRadius: BorderRadius.circular(16),
        onTap: onTap,
        child: Container(
          padding: const EdgeInsets.all(12),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(16),
            border: Border.all(color: AppColors.borderSoft),
          ),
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
                    Text(entry.seriesTitle, style: textTheme.titleMedium),
                    const SizedBox(height: 3),
                    Text(
                      '${entry.episodeTitle.isEmpty ? season : '${entry.episodeTitle} · '}${entry.watched ? 'Terminé' : ''}'
                          .trim(),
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
                tooltip: 'Supprimer de l’historique',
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
