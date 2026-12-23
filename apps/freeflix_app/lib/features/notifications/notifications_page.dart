import 'package:material_ui/material_ui.dart';

import '../../core/i18n.dart';
import '../../core/error_text.dart';
import '../../design/columns.dart';
import '../../design/tokens.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/notifications.dart';

class NotificationsPage extends StatefulWidget {
  const NotificationsPage({super.key});

  @override
  State<NotificationsPage> createState() => _NotificationsPageState();
}

class _NotificationsPageState extends State<NotificationsPage> {
  List<NewEpisode> _findings = const [];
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
      final findings = await scanNewEpisodes();
      if (!mounted) return;
      setState(() {
        _findings = findings;
        _loading = false;
      });
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _error = errorText(error);
      });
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
                    title: tr('Nouveaux épisodes'),
                    subtitle: tr('Depuis ta dernière lecture'),
                    trailing: IconButton(
                      tooltip: tr('Actualiser'),
                      onPressed: _loading ? null : _load,
                      icon: const Icon(Icons.refresh_rounded),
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
                      title: tr('Scan indisponible'),
                      message: _error!,
                      action: FilledButton.icon(
                        onPressed: _load,
                        icon: const Icon(Icons.refresh_rounded, size: 18),
                        label: Text(tr('Réessayer')),
                      ),
                    )
                  else if (_findings.isEmpty)
                    EmptyState(
                      icon: Icons.notifications_none_rounded,
                      title: tr('Aucun nouvel épisode détecté'),
                      message: tr(
                        'Le scan n’a rien trouvé pour les séries Anime-Sama de ton historique. Si la source est momentanément indisponible, réessaie dans un instant. Le scan relit le même historique que FreeFlix CLI.',
                      ),
                      action: FilledButton.icon(
                        onPressed: _load,
                        icon: const Icon(Icons.refresh_rounded, size: 18),
                        label: Text(tr('Actualiser')),
                      ),
                    )
                  else ...[
                    Text(
                      trCount(
                        _findings.length,
                        '{0} série avec un nouvel épisode',
                        '{0} séries avec un nouvel épisode',
                      ),
                      style: Theme.of(context).textTheme.titleMedium,
                    ),
                    const SizedBox(height: 14),
                    ColumnsLayout(
                      spacing: 12,
                      runSpacing: 12,
                      children: [
                        for (final finding in _findings)
                          _NewEpisodeCard(finding: finding),
                      ],
                    ),
                    const SizedBox(height: 6),
                    Text(
                      tr(
                        'Le scan vérifie les séries Anime-Sama de l’historique partagé avec le terminal.',
                      ),
                      style: Theme.of(context).textTheme.labelMedium
                          ?.copyWith(color: AppColors.muted),
                    ),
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

class _NewEpisodeCard extends StatelessWidget {
  const _NewEpisodeCard({required this.finding});

  final NewEpisode finding;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final added = finding.available - finding.current;
    return Container(
      padding: const EdgeInsets.all(18),
      decoration: BoxDecoration(
        color: AppColors.surface,
        borderRadius: BorderRadius.circular(18),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: Row(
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
            child: const Icon(
              Icons.notifications_active_rounded,
              color: AppColors.accent,
              size: 21,
            ),
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  finding.series,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: textTheme.titleMedium,
                ),
                if (finding.season.isNotEmpty) ...[
                  const SizedBox(height: 3),
                  Text(
                    finding.season,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: textTheme.bodyMedium?.copyWith(
                      color: AppColors.muted,
                    ),
                  ),
                ],
                const SizedBox(height: 10),
                Wrap(
                  spacing: 8,
                  runSpacing: 6,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text(
                      tr('Vu {0} → disponible {1}', [
                        finding.current,
                        finding.available,
                      ]),
                      style: textTheme.bodyLarge,
                    ),
                    if (added > 0)
                      InfoPill(
                        label: trCount(added, '+{0} épisode', '+{0} épisodes'),
                      ),
                  ],
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
