import 'dart:async';
import 'dart:io' show Platform;

import 'package:flutter/foundation.dart' show listEquals;
import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../core/i18n.dart';
import '../../core/shown.dart';
import '../../core/download_names.dart';
import '../../core/local_episodes.dart';
import '../../core/error_text.dart';
import '../../design/columns.dart';
import '../../design/poster.dart';
import '../../core/network.dart';
import '../../core/prefs.dart';
import '../../core/sizes.dart';
import '../../design/tokens.dart';
import 'active_download.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/downloads.dart';

class DownloadsPage extends StatefulWidget {
  const DownloadsPage({super.key});

  @override
  State<DownloadsPage> createState() => _DownloadsPageState();
}

class _DownloadsPageState extends State<DownloadsPage> with ShownAware {
  Timer? _timer;
  List<DownloadJob> _jobs = const [];
  bool _loading = true;
  bool _refreshing = false;
  String? _error;

  @override
  void onShown() => _refresh();

  @override
  void initState() {
    super.initState();
    unawaited(checkDownloads().catchError((_) {}));
    _refresh();
    _timer = Timer.periodic(const Duration(milliseconds: 700), (_) {
      if (shown) _refresh();
    });
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  Future<void> _refresh() async {
    if (_refreshing) return;
    _refreshing = true;
    try {
      final jobs = await downloadJobs();
      if (!mounted) return;
      if (!_loading && _error == null && listEquals(jobs, _jobs)) return;
      setState(() {
        _jobs = jobs;
        _loading = false;
        _error = null;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _error = errorText(error);
      });
    } finally {
      _refreshing = false;
    }
  }

  Future<void> _act(Future<void> Function() action) async {
    try {
      await action();
      await _refresh();
    } catch (error) {
      if (mounted) _snack(tr('Action impossible : {0}', [errorText(error)]));
    }
  }

  void _snack(String message) {
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(message)));
  }

  void _playLocal(DownloadJob job) {
    if (job.path.isEmpty) {
      _snack(tr('Le fichier terminé est introuvable.'));
      return;
    }
    // What it is, for the AniList list and the list of episodes.
    final about = localMetadata(job);
    context.push(
      Uri(
        path: '/player',
        queryParameters: {
          'url': job.path,
          'title': job.title,
          if (about != null) ...{
            'source': sourceOf(job.source, job.image),
            'series': about.seriesTitle,
            'season': about.seasonTitle,
            'episode': about.episodeTitle,
          },
        },
      ).toString(),
    );
  }

  Future<void> _deleteWatched(List<DownloadJob> watched) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        backgroundColor: AppColors.surface,
        title: Text(tr('Supprimer ce qui a été vu ?')),
        content: Text(
          watched.map((job) => trName(job.title)).take(8).join('\n') +
              (watched.length > 8 ? '\n…' : ''),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(tr('Annuler')),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(tr('Supprimer')),
          ),
        ],
      ),
    );
    if (confirmed != true) return;
    for (final job in watched) {
      await _act(() => removeDownload(id: job.id, deleteFile: true));
    }
  }

  Future<void> _delete(DownloadJob job) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        backgroundColor: AppColors.surface,
        title: Text(tr('Supprimer le téléchargement ?')),
        content: Text(
          job.status == 'completed'
              ? tr('Le fichier « {0} » sera supprimé du disque.', [job.title])
              : tr('La tâche sera retirée de la liste.'),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(tr('Annuler')),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(tr('Supprimer')),
          ),
        ],
      ),
    );
    if (confirmed != true) return;
    await _act(
      () => removeDownload(id: job.id, deleteFile: job.status == 'completed'),
    );
  }

  /// '', 'films' or 'series'.
  String _filter = '';

  static bool _isFilms(String folder) => folder == 'Films';

  /// A season under one title, its episodes in order.
  Map<String, List<DownloadJob>> _byFolder() {
    final folders = <String, List<DownloadJob>>{};
    for (final job in _jobs) {
      folders.putIfAbsent(shelfOf(job.folder, job.title), () => []).add(job);
    }
    for (final MapEntry(:key, :value) in folders.entries) {
      if (key.isNotEmpty && key != 'Films') {
        value.sort(
          (a, b) => episodeOrder(a.title).compareTo(episodeOrder(b.title)),
        );
      }
    }
    return folders;
  }

  List<Widget> _buildShelves() {
    final folders = _byFolder();
    final both =
        folders.keys.any(_isFilms) &&
        folders.keys.any((folder) => !_isFilms(folder));
    final filter = both ? _filter : '';
    final used = _jobs
        .where((job) => job.status == 'completed')
        .fold<double>(0, (sum, job) => sum + job.total);
    final files = _jobs.where((job) => job.status == 'completed').length;
    final left = downloadSpaceLeft();
    final moving = _jobs.any(
      (job) => job.status == 'running' || job.status == 'queued',
    );
    final stopped = _jobs
        .where((job) => job.status == 'paused' || job.status == 'error')
        .length;
    final watched = _jobs
        .where((job) => job.watched && job.status == 'completed')
        .toList();
    final held = prefs.wifiOnly && meteredNetwork.value && moving;
    return [
      if (held) ...[
        Text(
          tr('En attente du Wi-Fi, comme choisi dans les réglages.'),
          style: const TextStyle(color: AppColors.warning),
        ),
        const SizedBox(height: 14),
      ],
      Wrap(
        spacing: 8,
        runSpacing: 8,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          if (both)
            for (final (value, label) in [
              ('', tr('Tous')),
              ('films', tr('Films')),
              ('series', tr('Séries')),
            ])
              ChoiceChip(
                label: Text(label),
                showCheckmark: false,
                selected: filter == value,
                onSelected: (_) => setState(() => _filter = value),
              ),
          if (files > 0)
            Padding(
              padding: EdgeInsets.only(left: both ? 8 : 0),
              child: Text(
                [
                  trCount(files, '{0} vidéo prête', '{0} vidéos prêtes'),
                  if (used > 0) sizeLabel(used),
                  if (left > 0) tr('{0} libres', [sizeLabel(left)]),
                ].join(', '),
                style: const TextStyle(color: AppColors.muted),
              ),
            ),
        ],
      ),
      if (moving || stopped > 1 || watched.isNotEmpty) ...[
        const SizedBox(height: 14),
        Wrap(
          spacing: 10,
          runSpacing: 10,
          children: [
            if (moving)
              OutlinedButton.icon(
                onPressed: () => _act(pauseAllDownloads),
                icon: const Icon(Icons.pause_rounded, size: 18),
                label: Text(tr('Tout mettre en pause')),
              ),
            if (stopped > 1 || (stopped > 0 && moving))
              OutlinedButton.icon(
                onPressed: () => _act(resumeAllDownloads),
                icon: const Icon(Icons.play_arrow_rounded, size: 18),
                label: Text(tr('Tout reprendre')),
              ),
            if (watched.isNotEmpty)
              OutlinedButton.icon(
                onPressed: () => _deleteWatched(watched),
                icon: const Icon(Icons.auto_delete_outlined, size: 18),
                label: Text(
                  trCount(
                    watched.length,
                    'Supprimer l’épisode vu ({1})',
                    'Supprimer les {0} épisodes vus ({1})',
                    [sizeLabel(watched.fold(0, (sum, job) => sum + job.total))],
                  ),
                ),
              ),
          ],
        ),
      ],
      const SizedBox(height: 24),
      for (final MapEntry(key: folder, value: jobs) in folders.entries)
        if (filter.isEmpty || (filter == 'films') == _isFilms(folder)) ...[
          _FolderHeader(
            folder: folder,
            jobs: jobs,
            // Each film has its own poster.
            image: _isFilms(folder)
                ? ''
                : jobs
                      .map((job) => job.image)
                      .firstWhere(
                        (image) => image.isNotEmpty,
                        orElse: () => '',
                      ),
          ),
          const SizedBox(height: 12),
          ColumnsLayout(
            children: [
              for (final job in jobs)
                _DownloadRow(
                  key: ValueKey(job.id),
                  job: job,
                  showPoster: _isFilms(folder),
                  onPause: () => _act(() => pauseDownload(id: job.id)),
                  onResume: () => _act(() => resumeDownload(id: job.id)),
                  onCancel: () => _act(() => cancelDownload(id: job.id)),
                  onPlay: () => _playLocal(job),
                  onDelete: () => _delete(job),
                  onFirst: () => _act(() => downloadFirst(id: job.id)),
                ),
            ],
          ),
          const SizedBox(height: 30),
        ],
    ];
  }

  @override
  Widget build(BuildContext context) {
    final active = _jobs
        .where((job) => job.status == 'running' || job.status == 'pausing')
        .length;
    final queued = _jobs.where((job) => job.status == 'queued').length;
    return SafeArea(
      child: RefreshIndicator(
        color: AppColors.accent,
        backgroundColor: AppColors.surface,
        onRefresh: _refresh,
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
                    title: tr('Téléchargements'),
                    subtitle: tr('Regarder hors ligne'),
                    // On a phone the path only takes the place of the title.
                    trailing:
                        active + queued == 0 &&
                            MediaQuery.sizeOf(context).width < 600
                        ? null
                        : InfoPill(
                            label: active + queued > 0
                                ? tr('{0} en cours', [active]) +
                                      (queued > 0
                                          ? tr(' · {0} en attente', [queued])
                                          : '')
                                : '${Platform.isAndroid ? "Download" : "~/Downloads"}/FreeFlix',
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
                      title: tr('Téléchargements indisponibles'),
                      message: _error!,
                      action: FilledButton.icon(
                        onPressed: _refresh,
                        icon: const Icon(Icons.refresh_rounded, size: 18),
                        label: Text(tr('Réessayer')),
                      ),
                    )
                  else if (_jobs.isEmpty)
                    EmptyState(
                      icon: Icons.download_for_offline_outlined,
                      title: tr('Aucun téléchargement'),
                      message: tr(
                        'Ouvre un film ou une série et choisis « Télécharger ». Les fichiers iront dans {0}.',
                        ['${Platform.isAndroid ? "Download" : "~/Downloads"}/FreeFlix'],
                      ),
                    )
                  else
                    ..._buildShelves(),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _DownloadRow extends StatelessWidget {
  const _DownloadRow({
    super.key,
    required this.job,
    required this.showPoster,
    required this.onPause,
    required this.onResume,
    required this.onCancel,
    required this.onPlay,
    required this.onDelete,
    required this.onFirst,
  });

  final DownloadJob job;
  final bool showPoster;
  final VoidCallback onPause;
  final VoidCallback onResume;
  final VoidCallback onCancel;
  final VoidCallback onPlay;
  final VoidCallback onDelete;
  final VoidCallback onFirst;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final running = job.status == 'running' || job.status == 'pausing';
    final completed = job.status == 'completed';
    final waiting = job.status == 'queued';
    final failed = job.status == 'error';
    // One main action, always at the same place.
    final (icon, tooltip, action) = completed
        ? (Icons.play_arrow_rounded, tr('Lire'), onPlay)
        : running || waiting
        ? (Icons.pause_rounded, tr('Pause'), onPause)
        : (
            job.status == 'paused'
                ? Icons.play_arrow_rounded
                : Icons.refresh_rounded,
            job.status == 'paused' ? tr('Reprendre') : tr('Réessayer'),
            onResume,
          );
    final started = !completed && !failed && (running || job.percent > 0);
    final details = [
      if (running && job.speed.isNotEmpty)
        interfaceLanguage.value == 'en'
            ? tr(job.speed).replaceFirst('o/s', 'B/s')
            : tr(job.speed)
      else
        _statusLabel(job.status),
      if (started && job.received > 0)
        job.total > 0
            ? tr('{0} sur {1}', [sizeLabel(job.received), sizeLabel(job.total)])
            : sizeLabel(job.received),
      if (completed && job.total > 0) sizeLabel(job.total),
      if (job.watched) tr('Vu'),
      if (running && job.eta.isNotEmpty) tr('reste {0}', [job.eta]),
      if (job.quality.isNotEmpty) job.quality,
    ].join('   ');
    if (!completed) {
      return ActiveDownload(
        image: job.image,
        title: trName(episodeOf(job.title)),
        details: details,
        progress: job.percent / 100,
        active: running,
        error: failed ? _reason(job.error) : '',
        action: job.status == 'pausing' ? null : action,
        actionIcon: icon,
        actionLabel: tooltip,
        onRemove: running || waiting ? onCancel : onDelete,
        removeLabel: running || waiting ? tr('Annuler') : tr('Supprimer'),
        onFirst: waiting ? onFirst : null,
      );
    }
    return Material(
      color: Colors.transparent,
      child: InkWell(
        borderRadius: BorderRadius.circular(12),
        onTap: onPlay,
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 8),
          child: Row(
            children: [
              if (showPoster) ...[
                ClipRRect(
                  borderRadius: BorderRadius.circular(8),
                  child: SizedBox(
                    width: 62,
                    height: 93,
                    child: PosterImage(image: job.image, decodeWidth: 190),
                  ),
                ),
                const SizedBox(width: 14),
              ],
              IconButton.filled(
                tooltip: tooltip,
                onPressed: onPlay,
                style: IconButton.styleFrom(
                  backgroundColor: AppColors.accent,
                  foregroundColor: AppColors.bg,
                  fixedSize: const Size(46, 46),
                ),
                icon: Icon(icon, size: 24),
              ),
              const SizedBox(width: 14),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      trName(episodeOf(job.title)),
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: textTheme.titleMedium,
                    ),
                    const SizedBox(height: 3),
                    Text(
                      details,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: textTheme.labelMedium,
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 8),
              IconButton(
                tooltip: tr('Supprimer'),
                onPressed: onDelete,
                color: AppColors.muted,
                icon: const Icon(Icons.delete_outline_rounded),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Moves smoothly from one report to the next.
class _ProgressBar extends StatelessWidget {
  const _ProgressBar({required this.value, required this.active});

  final double value;
  final bool active;

  @override
  Widget build(BuildContext context) => TweenAnimationBuilder<double>(
    tween: Tween(end: value.clamp(0, 1)),
    duration: MediaQuery.disableAnimationsOf(context)
        ? Duration.zero
        : const Duration(milliseconds: 600),
    builder: (context, shown, _) => LinearProgressIndicator(
      value: shown,
      minHeight: 8,
      borderRadius: BorderRadius.circular(4),
      color: active ? AppColors.accent : AppColors.muted,
      backgroundColor: AppColors.surfaceAlt,
    ),
  );
}

/// The title of a season and, until it is complete, how far it is.
class _FolderHeader extends StatelessWidget {
  const _FolderHeader({
    required this.folder,
    required this.jobs,
    required this.image,
  });

  final String folder;
  final List<DownloadJob> jobs;
  final String image;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final done = jobs.where((job) => job.status == 'completed').length;
    final whole =
        jobs.fold<double>(
          0,
          (sum, job) => sum + (job.status == 'completed' ? 100 : job.percent),
        ) /
        jobs.length;
    final busy = jobs.length > 1 && done < jobs.length;
    final (series, season) = seriesAndSeason(folder);
    final size = jobs.fold<double>(
      0,
      (sum, job) => sum + (job.status == 'completed' ? job.total : 0),
    );
    final films = folder == 'Films';
    final facts = [
      if (season.isNotEmpty) trName(season),
      films
          ? trCount(jobs.length, '{0} film', '{0} films')
          : trCount(jobs.length, '{0} épisode', '{0} épisodes'),
      if (size > 0) sizeLabel(size),
    ].join(', ');
    return Row(
      children: [
        if (image.isNotEmpty) ...[
          ClipRRect(
            borderRadius: BorderRadius.circular(8),
            child: SizedBox(
              width: 72,
              height: 108,
              child: PosterImage(
                image: image,
                icon: Icons.tv_rounded,
                decodeWidth: 220,
              ),
            ),
          ),
          const SizedBox(width: 18),
        ],
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                films || folder == 'Épisodes' ? tr(series) : series,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: films
                    ? textTheme.titleLarge
                    : textTheme.headlineSmall?.copyWith(fontSize: 24),
              ),
              const SizedBox(height: 4),
              Text(facts, style: textTheme.labelMedium),
              if (busy) ...[
                const SizedBox(height: 10),
                _ProgressBar(
                  value: whole / 100,
                  active: jobs.any((job) => job.status == 'running'),
                ),
                const SizedBox(height: 5),
                Text(
                  tr('{0} sur {1} terminés, {2} %', [
                    done,
                    jobs.length,
                    whole.toStringAsFixed(0),
                  ]),
                  style: textTheme.labelMedium,
                ),
              ],
            ],
          ),
        ),
      ],
    );
  }
}

/// The engine explains itself in French; what the network says is technical.
String _reason(String error) =>
    RegExp(r'request failed|error sending|https?://|HTTP \d').hasMatch(error)
    ? errorText(error)
    : error;

String _statusLabel(String status) => switch (status) {
  'queued' => tr('En attente'),
  'running' => tr('Téléchargement'),
  'pausing' => tr('Mise en pause…'),
  'paused' => tr('En pause'),
  'cancelled' => tr('Annulé'),
  'completed' => tr('Terminé'),
  'error' => tr('Erreur'),
  _ => status.isEmpty ? tr('Statut inconnu') : status,
};
