import 'dart:async';

import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../design/smooth_scroll.dart';
import '../../core/clock.dart';
import '../../core/error_text.dart';
import '../../core/i18n.dart';
import '../../core/releases.dart';
import '../../core/shown.dart';
import '../../design/columns.dart';
import '../../design/poster.dart';
import '../../design/tokens.dart';
import '../../design/touches.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/notifications.dart';
import '../../src/rust/api/releases.dart';

/// Everything that came out for the viewer: the followed series, then the
/// ones that were started. Each series appears once.
class NotificationsPage extends StatefulWidget {
  const NotificationsPage({super.key});

  @override
  State<NotificationsPage> createState() => _NotificationsPageState();
}

class _NotificationsPageState extends State<NotificationsPage> with ShownAware {
  List<Release> _releases = const [];
  List<NewEpisode> _findings = const [];
  bool _loading = true;
  String? _error;
  DateTime? _at;

  /// New when the page was opened: they stay marked while it is read.
  final Set<String> _fresh = {};

  static String _keyOf(Release one) => '${one.source}|${one.title}';

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void onShown() {
    // Coming back before the end does not start everything again.
    if (_loading) return;
    final at = _at;
    if (at == null || DateTime.now().difference(at).inMinutes > 30) _load();
  }

  Future<void> _load() async {
    setState(() {
      _loading = true;
      _error = null;
      _releases = _known();
      _fresh.addAll([
        for (final one in _releases)
          if (!one.seen) _keyOf(one),
      ]);
    });
    // Seen now: the badge of the menu has done its work.
    unawaited(releasesSeen());
    try {
      final findings = await scanNewEpisodes().timeout(
        const Duration(seconds: 75),
      );
      if (!mounted) return;
      _at = DateTime.now();
      setState(() {
        _releases = _known();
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

  static List<Release> _known() {
    try {
      return releases();
    } catch (_) {
      return const [];
    }
  }

  @override
  Widget build(BuildContext context) {
    final followed = {for (final one in _releases) one.title};
    final others = _findings
        .where((finding) => !followed.contains(finding.series))
        .toList();
    final nothing = _releases.isEmpty && others.isEmpty;
    return SafeArea(
      child: RefreshIndicator(
        color: Look.accent,
        backgroundColor: Look.surface,
        onRefresh: _load,
        child: PageScroll(
          padding: pagePadding(context, top: 34),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              PageHeader(
                title: tr('Nouveaux épisodes'),
                subtitle: tr(
                  'Tes séries suivies et celles que tu as commencées',
                ),
                trailing: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    if (_fresh.isNotEmpty)
                      _NewLabel(
                        trCount(_fresh.length, '{0} nouveau', '{0} nouveaux'),
                      ),
                    IconButton(
                      tooltip: tr('Actualiser'),
                      onPressed: _loading ? null : _load,
                      icon: const Icon(Icons.refresh_rounded),
                    ),
                  ],
                ),
              ),
              if (_loading) ...[
                LinearProgressIndicator(
                  minHeight: 2,
                  color: Look.accent,
                  backgroundColor: Look.surfaceAlt,
                ),
                const SizedBox(height: 18),
              ],
              if (nothing && _loading) ...[
                Text(
                  tr('Recherche des nouveaux épisodes…'),
                  style: const TextStyle(color: AppColors.muted),
                ),
                const SizedBox(height: 10),
                const GhostLines(count: 4),
              ] else if (nothing && _error != null)
                EmptyState(
                  icon: Icons.cloud_off_rounded,
                  title: tr('Vérification impossible'),
                  message: _error!,
                  action: FilledButton.icon(
                    onPressed: _load,
                    icon: const Icon(Icons.refresh_rounded, size: 18),
                    label: Text(tr('Réessayer')),
                  ),
                )
              else if (nothing)
                EmptyState(
                  icon: Icons.notifications_none_rounded,
                  title: tr('Tu es à jour'),
                  message: tr(
                    'Aucun nouvel épisode pour tes séries. Ajoute une série à ta liste pour être prévenu.',
                  ),
                )
              else
                ColumnsLayout(
                  spacing: 12,
                  runSpacing: 12,
                  children: [
                    for (final release in _releases)
                      _Card(
                        image: release.image,
                        title: release.title,
                        text: releaseLabel(release),
                        fresh: _fresh.contains(_keyOf(release)),
                        onTap: () => context.push(releasePage(release)),
                      ),
                    for (final finding in others)
                      _Card(
                        image: finding.image,
                        title: finding.series,
                        text:
                            '${trName(finding.season)}, ${tr('vu {0} sur {1}', [finding.current, finding.available])}',
                        fresh: false,
                        onTap: () => context.push(
                          Uri(
                            path: '/detail',
                            queryParameters: {
                              'source': finding.source,
                              'url': finding.url,
                              'kind': '',
                              'title': finding.series,
                              'image': finding.image,
                              'keep': '1',
                            },
                          ).toString(),
                        ),
                      ),
                  ],
                ),
              if (_at case final at? when !_loading)
                Padding(
                  padding: const EdgeInsets.only(top: 18),
                  child: Center(
                    child: Ticking(
                      builder: (context) => Text(
                        tr('Vérifié {0}', [agoLabel(at, DateTime.now())]),
                        style: Theme.of(context).textTheme.labelMedium,
                      ),
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

class _NewLabel extends StatelessWidget {
  const _NewLabel(this.text);

  final String text;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
    decoration: BoxDecoration(
      color: Look.accent,
      borderRadius: BorderRadius.circular(7),
    ),
    child: Text(
      text,
      style: const TextStyle(
        fontSize: 11,
        height: 1.1,
        fontWeight: FontWeight.w800,
        color: AppColors.bg,
      ),
    ),
  );
}

class _Card extends StatelessWidget {
  const _Card({
    required this.image,
    required this.title,
    required this.text,
    required this.fresh,
    required this.onTap,
  });

  final String image;
  final String title;
  final String text;
  final bool fresh;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Material(
      color: Look.surface,
      clipBehavior: Clip.antiAlias,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(16),
        side: BorderSide(color: fresh ? Look.accent : AppColors.borderSoft),
      ),
      child: InkWell(
        onTap: onTap,
        child: Row(
          children: [
            SizedBox(
              width: 64,
              height: 96,
              child: PosterImage(
                image: image,
                title: title,
                icon: Icons.tv_rounded,
                decodeWidth: 200,
              ),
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
                          title,
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                          style: textTheme.titleMedium,
                        ),
                      ),
                      if (fresh) ...[
                        const SizedBox(width: 10),
                        _NewLabel(tr('Nouveau')),
                      ],
                    ],
                  ),
                  const SizedBox(height: 4),
                  Text(
                    text,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: textTheme.bodyMedium?.copyWith(
                      color: AppColors.muted,
                    ),
                  ),
                ],
              ),
            ),
            const Padding(
              padding: EdgeInsets.symmetric(horizontal: 12),
              child: Icon(Icons.chevron_right_rounded, color: AppColors.muted),
            ),
          ],
        ),
      ),
    );
  }
}
