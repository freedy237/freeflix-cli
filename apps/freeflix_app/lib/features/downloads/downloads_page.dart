import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../design/tokens.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/downloads.dart';

class DownloadsPage extends StatefulWidget {
  const DownloadsPage({super.key});

  @override
  State<DownloadsPage> createState() => _DownloadsPageState();
}

class _DownloadsPageState extends State<DownloadsPage> {
  Timer? _timer;
  List<DownloadJob> _jobs = const [];
  bool _loading = true;
  bool _refreshing = false;
  String? _error;

  @override
  void initState() {
    super.initState();
    _refresh();
    _timer = Timer.periodic(
      const Duration(milliseconds: 700),
      (_) => _refresh(),
    );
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
      setState(() {
        _jobs = jobs;
        _loading = false;
        _error = null;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _error = '$error';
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
      if (mounted) _snack('Action impossible : $error');
    }
  }

  void _snack(String message) {
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(message)));
  }

  void _playLocal(DownloadJob job) {
    if (job.path.isEmpty) {
      _snack('Le fichier terminé est introuvable.');
      return;
    }
    context.push(
      Uri(
        path: '/player',
        queryParameters: {
          'url': job.path,
          'title': job.title,
        },
      ).toString(),
    );
  }

  Future<void> _delete(DownloadJob job) async {
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        backgroundColor: AppColors.surface,
        title: const Text('Supprimer le téléchargement ?'),
        content: Text(
          job.status == 'completed'
              ? 'Le fichier « ${job.title} » sera supprimé du disque.'
              : 'La tâche sera retirée de la liste.',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: const Text('Annuler'),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: const Text('Supprimer'),
          ),
        ],
      ),
    );
    if (confirmed != true) return;
    await _act(
      () => removeDownload(
        id: job.id,
        deleteFile: job.status == 'completed',
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final active = _jobs
        .where((job) => job.status == 'running' || job.status == 'pausing')
        .length;
    return SafeArea(
      child: RefreshIndicator(
        color: AppColors.accent,
        backgroundColor: AppColors.surface,
        onRefresh: _refresh,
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
                    title: 'Téléchargements',
                    subtitle: 'Regarder hors ligne',
                    trailing: InfoPill(
                      label: active > 0
                          ? '$active en cours'
                          : '~/Downloads/FreeFlix',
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
                      title: 'Téléchargements indisponibles',
                      message: _error!,
                      action: FilledButton.icon(
                        onPressed: _refresh,
                        icon: const Icon(Icons.refresh_rounded, size: 18),
                        label: const Text('Réessayer'),
                      ),
                    )
                  else if (_jobs.isEmpty)
                    const EmptyState(
                      icon: Icons.download_for_offline_outlined,
                      title: 'Aucun téléchargement',
                      message:
                          'Ouvre un film ou une série et choisis « Télécharger ». Les fichiers iront dans ~/Downloads/FreeFlix.',
                    )
                  else
                    for (final job in _jobs)
                      Padding(
                        padding: const EdgeInsets.only(bottom: 12),
                        child: _DownloadCard(
                          job: job,
                          onPause: () => _act(() => pauseDownload(id: job.id)),
                          onResume: () =>
                              _act(() => resumeDownload(id: job.id)),
                          onCancel: () => _act(() => cancelDownload(id: job.id)),
                          onPlay: () => _playLocal(job),
                          onDelete: () => _delete(job),
                        ),
                      ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _DownloadCard extends StatelessWidget {
  const _DownloadCard({
    required this.job,
    required this.onPause,
    required this.onResume,
    required this.onCancel,
    required this.onPlay,
    required this.onDelete,
  });

  final DownloadJob job;
  final VoidCallback onPause;
  final VoidCallback onResume;
  final VoidCallback onCancel;
  final VoidCallback onPlay;
  final VoidCallback onDelete;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final running = job.status == 'running' || job.status == 'pausing';
    final completed = job.status == 'completed';
    final retryable =
        job.status == 'paused' || job.status == 'error' || job.status == 'cancelled';
    return Container(
      padding: const EdgeInsets.all(18),
      decoration: BoxDecoration(
        color: AppColors.surface,
        borderRadius: BorderRadius.circular(18),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Container(
                width: 44,
                height: 44,
                decoration: BoxDecoration(
                  color: AppColors.surfaceAlt,
                  borderRadius: BorderRadius.circular(12),
                  border: Border.all(color: AppColors.borderSoft),
                ),
                child: Icon(
                  completed
                      ? Icons.download_done_rounded
                      : job.status == 'error'
                          ? Icons.error_outline_rounded
                          : Icons.downloading_rounded,
                  color: completed
                      ? AppColors.success
                      : job.status == 'error'
                          ? AppColors.error
                          : AppColors.accent,
                ),
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      job.title,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: textTheme.titleMedium,
                    ),
                    const SizedBox(height: 4),
                    Wrap(
                      spacing: 8,
                      runSpacing: 6,
                      children: [
                        InfoPill(label: _statusLabel(job.status)),
                        if (job.quality.isNotEmpty)
                          InfoPill(label: job.quality),
                      ],
                    ),
                  ],
                ),
              ),
            ],
          ),
          if (running) ...[
            const SizedBox(height: 14),
            LinearProgressIndicator(
              value: job.percent > 0 ? job.percent / 100 : null,
              color: AppColors.accent,
              backgroundColor: AppColors.surfaceAlt,
            ),
            const SizedBox(height: 8),
            Text(
              '${job.percent.toStringAsFixed(0)} %'
              '${job.speed.isNotEmpty ? ' · ${job.speed}' : ''}'
              '${job.eta.isNotEmpty ? ' · ${job.eta}' : ''}',
              style: textTheme.labelMedium,
            ),
          ],
          if ((job.status == 'error' || job.status == 'paused') &&
              job.error.isNotEmpty) ...[
            const SizedBox(height: 10),
            Text(
              job.error,
              maxLines: 3,
              overflow: TextOverflow.ellipsis,
              style: textTheme.bodyMedium?.copyWith(
                color: job.status == 'error'
                    ? AppColors.error
                    : AppColors.info,
              ),
            ),
          ],
          if (completed && job.path.isNotEmpty) ...[
            const SizedBox(height: 10),
            SelectableText(
              job.path,
              style: textTheme.labelMedium?.copyWith(color: AppColors.info),
            ),
          ],
          const SizedBox(height: 12),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              if (job.status == 'running')
                OutlinedButton.icon(
                  onPressed: onPause,
                  icon: const Icon(Icons.pause_rounded, size: 18),
                  label: const Text('Pause'),
                ),
              if (retryable)
                OutlinedButton.icon(
                  onPressed: onResume,
                  icon: const Icon(Icons.refresh_rounded, size: 18),
                  label: Text(job.status == 'paused' ? 'Reprendre' : 'Réessayer'),
                ),
              if (running || job.status == 'pausing' || job.status == 'paused')
                TextButton.icon(
                  onPressed: onCancel,
                  icon: const Icon(Icons.cancel_outlined, size: 18),
                  label: const Text('Annuler'),
                ),
              if (completed)
                FilledButton.icon(
                  onPressed: onPlay,
                  icon: const Icon(Icons.play_arrow_rounded, size: 18),
                  label: const Text('Lire'),
                ),
              TextButton.icon(
                onPressed: onDelete,
                icon: const Icon(Icons.delete_outline_rounded, size: 18),
                label: const Text('Supprimer'),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

String _statusLabel(String status) => switch (status) {
      'running' => 'Téléchargement',
      'pausing' => 'Mise en pause…',
      'paused' => 'En pause',
      'cancelled' => 'Annulé',
      'completed' => 'Terminé',
      'error' => 'Erreur',
      _ => status.isEmpty ? 'Statut inconnu' : status,
    };
