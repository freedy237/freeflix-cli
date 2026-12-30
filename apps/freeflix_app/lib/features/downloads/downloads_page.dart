import 'dart:async';
import 'dart:io' show File;

import 'package:flutter/foundation.dart' show listEquals, mapEquals;
import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../design/smooth_scroll.dart';
import '../../core/clock.dart';
import '../../core/i18n.dart';
import '../../core/shown.dart';
import '../../core/download_names.dart';
import '../../core/folders.dart';
import '../../core/local_episodes.dart';
import '../../core/local_pages.dart';
import '../../core/error_text.dart';
import '../../design/columns.dart';
import '../../design/poster.dart';
import '../../core/network.dart';
import '../../core/prefs.dart';
import '../../core/sizes.dart';
import '../../core/titles.dart';
import '../../design/tokens.dart';
import '../../design/touches.dart';
import 'active_download.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/downloads.dart';
import '../../src/rust/api/state.dart';
import '../../core/device.dart';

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
  void onShown() {
    _refresh();
    // Something may have been watched meanwhile.
    unawaited(_readPlaces());
  }

  /// Where each finished video was left, by the number of its download.
  Map<String, ResumeInfo> _places = const {};

  Future<void> _readPlaces() async {
    final seasons = <(String, String), List<(String, String)>>{};
    for (final job in _jobs) {
      if (job.status != 'completed') continue;
      final about = localMetadata(job);
      if (about == null) continue;
      (seasons[(about.seriesTitle, about.seasonTitle)] ??= []).add((
        job.id,
        about.episodeTitle,
      ));
    }
    final places = <String, ResumeInfo>{};
    for (final MapEntry(:key, :value) in seasons.entries) {
      try {
        final points = await seasonProgress(
          seriesTitle: key.$1,
          seasonTitle: key.$2,
          episodeTitles: [for (final (_, episode) in value) episode],
        ).timeout(const Duration(seconds: 5));
        for (final (index, point) in points.indexed) {
          places[value[index].$1] = point;
        }
      } catch (_) {
        // Only a bar under the title.
      }
    }
    if (mounted && !mapEquals(places, _places)) {
      setState(() => _places = places);
    }
  }

  @override
  void initState() {
    super.initState();
    unawaited(checkDownloads().catchError((_) {}));
    _refresh();
    _timer = Timer.periodic(const Duration(milliseconds: 700), (timer) {
      // Nothing moves: a look now and then is enough.
      final moving = _jobs.any(
        (job) => const {'running', 'queued', 'pausing'}.contains(job.status),
      );
      if (shown && (moving || timer.tick % 6 == 0)) _refresh();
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
      final jobs = [
        for (final job in await downloadJobs())
          if (!_leaving.contains(job.id)) job,
      ];
      if (!mounted) return;
      if (!_loading && _error == null && listEquals(jobs, _jobs)) return;
      int ready(List<DownloadJob> all) =>
          all.where((job) => job.status == 'completed').length;
      final more = ready(jobs) != ready(_jobs);
      setState(() {
        _jobs = jobs;
        _loading = false;
        _error = null;
      });
      if (more) unawaited(_readPlaces());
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

  /// Selected to be deleted together; null outside of that mode.
  Set<String>? _selected;

  void _select(String id) => setState(() {
    final selected = _selected ??= {};
    if (!selected.remove(id)) selected.add(id);
  });

  Future<void> _playLocal(DownloadJob job) async {
    if (job.path.isEmpty || !await File(job.path).exists()) {
      // Moved or deleted by another application: the list learns it.
      unawaited(checkDownloads().then((_) => _refresh()).catchError((_) {}));
      if (mounted) {
        _snack(
          tr(
            'Ce fichier n’est plus dans le dossier : il a été déplacé ou supprimé.',
          ),
        );
      }
      return;
    }
    if (!mounted) return;
    context.push(localRoute(job));
  }

  Future<void> _openFolder([String folder = '']) async {
    if (await openFolder(folder.isEmpty ? downloadFolder() : folder)) return;
    if (mounted) _snack(tr('Aucune application pour ouvrir ce dossier.'));
  }

  Future<void> _share(DownloadJob job) async {
    if (await shareFile(job.path)) return;
    if (mounted) _snack(tr('Ce fichier ne peut pas être partagé d’ici.'));
  }

  Future<void> _cancel(DownloadJob job) async {
    // A few percent are quickly downloaded again.
    if (job.percent < 5) return _act(() => cancelDownload(id: job.id));
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        backgroundColor: Look.surface,
        title: Text(tr('Annuler ce téléchargement ?')),
        content: Text(
          tr('{0} % sont déjà là et seront perdus. « Pause » les garde.', [
            job.percent.floor(),
          ]),
        ),
        actions: [
          TextButton(
            autofocus: true,
            onPressed: () => Navigator.pop(context, false),
            child: Text(tr('Continuer le téléchargement')),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(tr('Annuler')),
          ),
        ],
      ),
    );
    if (confirmed == true) await _act(() => cancelDownload(id: job.id));
  }

  Future<void> _deleteTogether(List<DownloadJob> jobs, String title) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        backgroundColor: Look.surface,
        title: Text(title),
        content: Text(
          jobs.map((job) => trName(job.title)).take(8).join('\n') +
              (jobs.length > 8 ? '\n…' : ''),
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
    // The list is only drawn again once, and one failure leaves the others.
    Object? failure;
    for (final job in jobs) {
      try {
        await removeDownload(id: job.id, deleteFile: job.status == 'completed');
        await LocalPages.forget(job.id);
      } catch (error) {
        failure ??= error;
      }
    }
    if (!mounted) return;
    setState(() => _selected = null);
    await _refresh();
    if (failure != null && mounted) {
      _snack(tr('Action impossible : {0}', [errorText(failure)]));
    }
  }

  Future<void> _delete(DownloadJob job) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        backgroundColor: Look.surface,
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
    await _act(() async {
      await removeDownload(id: job.id, deleteFile: job.status == 'completed');
      await LocalPages.forget(job.id);
    });
  }

  /// Swept away, and deleted for good once it can no longer be undone.
  final Set<String> _leaving = {};

  void _sweep(DownloadJob job) {
    setState(() {
      _leaving.add(job.id);
      _jobs = [
        for (final one in _jobs)
          if (one.id != job.id) one,
      ];
    });
    final messenger = ScaffoldMessenger.of(context)..hideCurrentSnackBar();
    final bar = messenger.showSnackBar(
      SnackBar(
        persist: false,
        duration: const Duration(seconds: 7),
        content: Text(tr('Supprimé : {0}', [trName(job.title)])),
        action: SnackBarAction(label: tr('Annuler'), onPressed: () {}),
      ),
    );
    unawaited(
      bar.closed.then((reason) async {
        try {
          if (reason != SnackBarClosedReason.action) {
            await removeDownload(id: job.id, deleteFile: true);
            await LocalPages.forget(job.id);
          }
        } catch (_) {
          // It comes back in the list.
        }
        _leaving.remove(job.id);
        if (mounted) await _refresh();
      }),
    );
  }

  static const _part = 24;

  /// '', 'films' or 'series'.
  String _filter = '';

  String _order = prefs.downloadOrder;
  Set<String> _folded = prefs.foldedSeasons;

  void _sort(String order) {
    setState(() => _order = order);
    unawaited(prefs.set('download.order', order, quietly: true));
  }

  void _fold(String folder) {
    setState(() {
      _folded = {..._folded};
      if (!_folded.remove(folder)) _folded.add(folder);
    });
    unawaited(prefs.set('download.folded', _folded.toList(), quietly: true));
  }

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
    return sortShelves(folders, _order);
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
    final all = downloadSpaceTotal();
    final disk = all > 0 && left > 0;
    final moving = _jobs.any(
      (job) => job.status == 'running' || job.status == 'queued',
    );
    final stopped = _jobs
        .where((job) => job.status == 'paused' || job.status == 'error')
        .length;
    final watched = _jobs
        .where((job) => job.watched && job.status == 'completed')
        .toList();
    final running = _jobs.where((job) => job.status == 'running').toList();
    final speed = totalSpeed(running.map((job) => job.speed));
    final selected = _selected;
    // What is being chosen must be seen.
    bool folded(String folder) => selected == null && _folded.contains(folder);
    final (part: whole, seconds: wait) = wholeProgress(_jobs);
    final several =
        _jobs
            .where(
              (job) =>
                  const {'running', 'queued', 'pausing'}.contains(job.status),
            )
            .length >
        1;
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
                  if (used > 0 && !disk) sizeLabel(used),
                  if (left > 0 && !disk) tr('{0} libres', [sizeLabel(left)]),
                ].join(', '),
                style: const TextStyle(color: AppColors.muted),
              ),
            ),
        ],
      ),
      if (several) ...[
        const SizedBox(height: 14),
        _WholeBar(
          part: whole,
          active: running.isNotEmpty,
          facts: [
            tr('En tout : {0} %', [(whole * 100).floor()]),
            if (speed > 0) tr('{0}/s en tout', [sizeLabel(speed)]),
            if (wait > 0) etaLabel('${wait}s'),
            if (wait > 0) endLabel(DateTime.now(), Duration(seconds: wait)),
          ],
        ),
      ],
      if (disk) ...[
        const SizedBox(height: 14),
        _DiskBar(videos: used, left: left, all: all),
      ],
      const SizedBox(height: 14),
      if (selected != null)
        Wrap(
          spacing: 10,
          runSpacing: 10,
          children: [
            FilledButton.icon(
              onPressed: selected.isEmpty
                  ? null
                  : () => _deleteTogether(
                      _jobs.where((job) => selected.contains(job.id)).toList(),
                      trCount(
                        selected.length,
                        'Supprimer la vidéo choisie ?',
                        'Supprimer les {0} vidéos choisies ?',
                      ),
                    ),
              icon: const Icon(Icons.delete_outline_rounded, size: 18),
              label: Text(tr('Supprimer ({0})', [selected.length])),
            ),
            OutlinedButton(
              onPressed: () => setState(
                () => _selected = {
                  for (final job in _jobs)
                    if (job.status == 'completed') job.id,
                },
              ),
              child: Text(tr('Tout choisir')),
            ),
            TextButton(
              onPressed: () => setState(() => _selected = null),
              child: Text(tr('Terminer')),
            ),
          ],
        )
      else
        Wrap(
          spacing: 10,
          runSpacing: 10,
          children: [
            OutlinedButton.icon(
              onPressed: _openFolder,
              icon: const Icon(Icons.folder_open_rounded, size: 18),
              label: Text(tr('Ouvrir le dossier')),
            ),
            if (folders.length > 1 || (folders['Films']?.length ?? 0) > 2)
              _SortButton(order: _order, onChanged: _sort),
            if (files > 1)
              OutlinedButton.icon(
                onPressed: () => setState(() => _selected = {}),
                icon: const Icon(Icons.checklist_rounded, size: 18),
                label: Text(tr('Choisir plusieurs')),
              ),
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
                onPressed: () =>
                    _deleteTogether(watched, tr('Supprimer ce qui a été vu ?')),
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
            folded: folded(folder),
            onFold: jobs.length > 1 && selected == null
                ? () => _fold(folder)
                : null,
          ),
          const SizedBox(height: 12),
          // By parts of two dozens, full rows whatever the columns: only what
          // is near the screen is built.
          for (
            var start = folded(folder) ? jobs.length : 0;
            start < jobs.length;
            start += _part
          )
            ColumnsLayout(
              children: [
                for (final job in jobs.skip(start).take(_part))
                  _DownloadRow(
                    key: ValueKey(job.id),
                    job: job,
                    place: _places[job.id],
                    showPoster: _isFilms(folder),
                    onPause: () => _act(() => pauseDownload(id: job.id)),
                    onResume: () => _act(() => resumeDownload(id: job.id)),
                    onCancel: () => _cancel(job),
                    selected: selected?.contains(job.id),
                    onSelect: () => _select(job.id),
                    onShare: isPhone ? () => _share(job) : null,
                    onFolder: () => _openFolder(File(job.path).parent.path),
                    onPlay: () => _playLocal(job),
                    onDelete: () => _delete(job),
                    onSweep: isPhone && !isTv && selected == null
                        ? () => _sweep(job)
                        : null,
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
        color: Look.accent,
        backgroundColor: Look.surface,
        onRefresh: _refresh,
        child: SmoothScroll(
          builder: (context, controller) => CustomScrollView(
            controller: controller,
            physics: const AlwaysScrollableScrollPhysics(),
            slivers: [
              SliverPadding(
                padding: pagePadding(context, top: 34),
                sliver: SliverList.list(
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
                                  : nameOf(downloadFolder()),
                            ),
                    ),
                    if (_loading)
                      const GhostLines()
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
                          [downloadFolder()],
                        ),
                      )
                    else
                      ..._buildShelves(),
                  ],
                ),
              ),
            ],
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
    required this.place,
    required this.showPoster,
    required this.onPause,
    required this.onResume,
    required this.onCancel,
    required this.onPlay,
    required this.onDelete,
    required this.onFirst,
    required this.selected,
    required this.onSelect,
    required this.onShare,
    required this.onFolder,
    required this.onSweep,
  });

  /// Null when a swipe does nothing.
  final VoidCallback? onSweep;

  /// Null when nothing is being chosen.
  final bool? selected;
  final VoidCallback onSelect;
  final VoidCallback? onShare;
  final VoidCallback onFolder;

  /// Where it was left, null when nobody knows.
  final ResumeInfo? place;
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
    final watched = job.watched || (place?.watched ?? false);
    final length = place?.duration ?? 0;
    final seen = watched || length <= 0
        ? 0.0
        : (place!.position / length).clamp(0.0, 1.0);
    final left = seen > 0 ? ((length - place!.position) / 60).round() : 0;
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
      if (completed && watched) tr('Vu'),
      if (left > 0) tr('Reste {0} min', [left]),
      if (running && job.eta.isNotEmpty) etaLabel(job.eta),
      if (job.quality.isNotEmpty) job.quality,
    ].join('   ');
    if (!completed) {
      return ActiveDownload(
        image: job.image,
        title: trName(episodeOf(job.title)),
        details: details,
        progress: job.percent / 100,
        active: running,
        error: failed ? reasonOf(job.error) : '',
        note: switch (running ? minutesLeft(job.eta) : null) {
          final minutes? when minutes > 1 => endLabel(
            DateTime.now(),
            Duration(minutes: minutes),
          ),
          _ => '',
        },
        action: job.status == 'pausing' ? null : action,
        actionIcon: icon,
        actionLabel: tooltip,
        onRemove: running || waiting ? onCancel : onDelete,
        removeLabel: running || waiting ? tr('Annuler') : tr('Supprimer'),
        onFirst: waiting ? onFirst : null,
      );
    }
    final row = Material(
      color: Colors.transparent,
      child: InkWell(
        borderRadius: BorderRadius.circular(12),
        onTap: selected == null ? onPlay : onSelect,
        onLongPress: onSelect,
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
                    child: PosterImage(
                      image: job.image,
                      title: job.title,
                      decodeWidth: 190,
                    ),
                  ),
                ),
                const SizedBox(width: 14),
              ],
              IconButton.filled(
                tooltip: tooltip,
                onPressed: onPlay,
                style: IconButton.styleFrom(
                  backgroundColor: Look.accent,
                  foregroundColor: Look.bg,
                  fixedSize: const Size(46, 46),
                ),
                icon: Icon(icon, size: 24),
              ),
              const SizedBox(width: 14),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Flexible(
                          child: Text(
                            trName(episodeOf(job.title)),
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                            style: textTheme.titleMedium?.copyWith(
                              color: watched ? AppColors.muted : null,
                            ),
                          ),
                        ),
                        if (watched)
                          const Padding(
                            padding: EdgeInsets.only(left: 8),
                            child: Icon(
                              Icons.check_circle_rounded,
                              size: 17,
                              color: AppColors.success,
                            ),
                          )
                        else if (seen == 0)
                          // Never opened: a point, like a message not read.
                          Tooltip(
                            message: tr('Pas encore regardé'),
                            child: Container(
                              width: 8,
                              height: 8,
                              margin: const EdgeInsets.only(left: 9),
                              decoration: BoxDecoration(
                                color: Look.accent,
                                shape: BoxShape.circle,
                              ),
                            ),
                          ),
                      ],
                    ),
                    const SizedBox(height: 3),
                    Text(
                      details,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: textTheme.labelMedium,
                    ),
                    if (seen > 0) ...[
                      const SizedBox(height: 7),
                      LinearProgressIndicator(
                        value: seen,
                        minHeight: 3,
                        borderRadius: BorderRadius.circular(2),
                        color: Look.accent,
                        backgroundColor: Look.surfaceAlt,
                      ),
                    ],
                  ],
                ),
              ),
              const SizedBox(width: 8),
              if (selected != null)
                Checkbox(value: selected, onChanged: (_) => onSelect())
              else
                PopupMenuButton<VoidCallback>(
                  tooltip: tr('Options'),
                  color: Look.surfaceAlt,
                  iconColor: AppColors.muted,
                  onSelected: (action) => action(),
                  itemBuilder: (context) => [
                    for (final (action, label) in [
                      if (onShare != null) (onShare!, tr('Partager')),
                      (onFolder, tr('Ouvrir le dossier')),
                      (onSelect, tr('Choisir')),
                      (onDelete, tr('Supprimer')),
                    ])
                      PopupMenuItem(value: action, child: Text(label)),
                  ],
                ),
            ],
          ),
        ),
      ),
    );
    return SweepAway(key: ValueKey(job.id), onSwept: onSweep, child: row);
  }
}

/// Everything on its way, as one.
class _WholeBar extends StatelessWidget {
  const _WholeBar({
    required this.part,
    required this.active,
    required this.facts,
  });

  final double part;
  final bool active;
  final List<String> facts;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Wrap(
        spacing: 18,
        runSpacing: 2,
        children: [
          for (final (index, fact) in facts.indexed)
            Text(
              fact,
              style: Theme.of(context).textTheme.labelMedium
                  ?.copyWith(color: index == 0 ? AppColors.text : null),
            ),
        ],
      ),
      const SizedBox(height: 8),
      _ProgressBar(value: part, active: active),
      const SizedBox(height: 8),
    ],
  );
}

class _SortButton extends StatelessWidget {
  const _SortButton({required this.order, required this.onChanged});

  final String order;
  final ValueChanged<String> onChanged;

  @override
  Widget build(BuildContext context) {
    final choices = [
      ('', tr('Récents')),
      ('title', tr('De A à Z')),
      ('size', tr('Les plus lourds')),
    ];
    return MenuAnchor(
      menuChildren: [
        for (final (value, label) in choices)
          MenuItemButton(
            leadingIcon: Icon(
              Icons.check_rounded,
              size: 18,
              color: value == order ? Look.accent : Colors.transparent,
            ),
            onPressed: () => onChanged(value),
            child: Text(label),
          ),
      ],
      builder: (context, menu, _) => OutlinedButton.icon(
        onPressed: () => menu.isOpen ? menu.close() : menu.open(),
        icon: const Icon(Icons.sort_rounded, size: 18),
        label: Text(
          choices
              .firstWhere((one) => one.$1 == order, orElse: () => choices.first)
              .$2,
        ),
      ),
    );
  }
}

/// The disk at a glance: the videos, the other files, what is free.
class _DiskBar extends StatelessWidget {
  const _DiskBar({required this.videos, required this.left, required this.all});

  final double videos;
  final double left;
  final double all;

  @override
  Widget build(BuildContext context) {
    final others = (all - left - videos).clamp(0.0, all);
    final parts = [
      (tr('Vidéos'), videos, Look.accent),
      (tr('Autres fichiers'), others, AppColors.muted),
      (tr('Libre'), left, Look.surfaceAlt),
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        ClipRRect(
          borderRadius: BorderRadius.circular(4),
          child: SizedBox(
            height: 8,
            child: Row(
              children: [
                for (final (_, bytes, color) in parts)
                  if (bytes > 0)
                    Expanded(
                      // A few videos on a large disk are still seen.
                      flex: (bytes / all * 1000).round().clamp(6, 1000),
                      child: ColoredBox(
                        color: color,
                        child: const SizedBox.expand(),
                      ),
                    ),
              ],
            ),
          ),
        ),
        const SizedBox(height: 8),
        Wrap(
          spacing: 18,
          runSpacing: 4,
          children: [
            for (final (name, bytes, color) in parts)
              Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Container(
                    width: 9,
                    height: 9,
                    decoration: BoxDecoration(
                      color: color,
                      shape: BoxShape.circle,
                      border: Border.all(color: AppColors.border),
                    ),
                  ),
                  const SizedBox(width: 6),
                  Text(
                    '$name · ${sizeLabel(bytes)}',
                    style: Theme.of(context).textTheme.labelMedium,
                  ),
                ],
              ),
          ],
        ),
      ],
    );
  }
}

class _ProgressBar extends StatelessWidget {
  const _ProgressBar({required this.value, required this.active});

  final double value;
  final bool active;

  @override
  Widget build(BuildContext context) => Sliding(
    progress: value.clamp(0, 1),
    builder: (context, shown) => LinearProgressIndicator(
      value: shown,
      minHeight: 8,
      borderRadius: BorderRadius.circular(4),
      color: active ? Look.accent : AppColors.muted,
      backgroundColor: Look.surfaceAlt,
    ),
  );
}

/// The title of a season and, until it is complete, how far it is.
class _FolderHeader extends StatelessWidget {
  const _FolderHeader({
    required this.folder,
    required this.jobs,
    required this.image,
    required this.folded,
    required this.onFold,
  });

  final bool folded;

  /// Null when there is nothing to fold away.
  final VoidCallback? onFold;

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
    final row = Row(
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
        if (onFold != null)
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 8),
            child: AnimatedRotation(
              turns: folded ? -0.25 : 0,
              duration: MediaQuery.disableAnimationsOf(context)
                  ? Duration.zero
                  : const Duration(milliseconds: 180),
              child: const Icon(
                Icons.expand_more_rounded,
                size: 28,
                color: AppColors.muted,
              ),
            ),
          ),
      ],
    );
    if (onFold == null) return row;
    return Tooltip(
      message: folded ? tr('Déplier') : tr('Replier'),
      child: InkWell(
        borderRadius: BorderRadius.circular(12),
        onTap: onFold,
        child: row,
      ),
    );
  }
}

/// Seasons and films in the [order] asked. What is on its way stays first,
/// and the episodes of a season always follow each other.
@visibleForTesting
Map<String, List<DownloadJob>> sortShelves(
  Map<String, List<DownloadJob>> shelves,
  String order,
) {
  if (order != 'title' && order != 'size') return shelves;
  double size(Iterable<DownloadJob> jobs) => jobs
      .where((job) => job.status == 'completed')
      .fold(0, (sum, job) => sum + job.total);
  bool busy(Iterable<DownloadJob> jobs) =>
      jobs.any((job) => job.status != 'completed');
  int compare(
    (String, Iterable<DownloadJob>) a,
    (String, Iterable<DownloadJob>) b,
  ) {
    if (busy(a.$2) != busy(b.$2)) return busy(a.$2) ? -1 : 1;
    return order == 'title'
        ? plain(a.$1).compareTo(plain(b.$1))
        : size(b.$2).compareTo(size(a.$2));
  }

  final entries = shelves.entries.toList()
    ..sort((a, b) => compare((a.key, a.value), (b.key, b.value)));
  return {
    for (final MapEntry(:key, :value) in entries)
      key: key == 'Films'
          ? ([...value]
              ..sort((a, b) => compare((a.title, [a]), (b.title, [b]))))
          : value,
  };
}

/// From 0 to 1 for all that is on its way, and the seconds it still takes; 0
/// when that is not known.
@visibleForTesting
({double part, int seconds}) wholeProgress(List<DownloadJob> jobs) {
  final moving = [
    for (final job in jobs)
      if (const {'running', 'queued', 'pausing'}.contains(job.status)) job,
  ];
  if (moving.isEmpty) return (part: 0, seconds: 0);
  final part =
      moving.fold<double>(0, (sum, job) => sum + job.percent) /
      moving.length /
      100;
  final speed = totalSpeed(
    moving.where((job) => job.status == 'running').map((job) => job.speed),
  );
  // One whose size is not known yet would make the others lie.
  if (speed <= 0 || moving.any((job) => job.total <= 0)) {
    return (part: part, seconds: 0);
  }
  final left = moving.fold<double>(
    0,
    (sum, job) => sum + (job.total - job.received).clamp(0, job.total),
  );
  return (part: part, seconds: (left / speed).ceil());
}

/// "850 Ko/s" and "1.2 Mo/s" together, in bytes per second.
@visibleForTesting
double totalSpeed(Iterable<String> speeds) => speeds.fold(0, (sum, speed) {
  final match = RegExp(r'([\d.]+) ([KM])o/s').firstMatch(speed);
  final value = double.tryParse(match?[1] ?? '') ?? 0;
  return sum + value * (match?[2] == 'M' ? 1e6 : 1e3);
});

/// The engine explains itself in French; what the network says is technical.
@visibleForTesting
String reasonOf(String error) {
  // "Reason. Nouvel essai automatique dans 5 min."
  final retry = RegExp(r'\s*Nouvel essai automatique dans (\d+) (h|min)\.$')
      .firstMatch(error);
  if (retry == null) return _reason(error);
  final again = retry[2] == 'h'
      ? tr('Nouvel essai automatique dans {0} h.', [retry[1]])
      : tr('Nouvel essai automatique dans {0} min.', [retry[1]]);
  return '${_reason(error.substring(0, retry.start))} $again';
}

String _reason(String error) =>
    error.contains('\n') ||
        RegExp(
          r'request failed|error sending|https?://|HTTP \d|ERROR|WARNING|[{<`]',
        ).hasMatch(error)
    ? errorText(error)
    : tr(error);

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
