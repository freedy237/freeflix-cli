import 'package:material_ui/material_ui.dart';

import '../../design/smooth_scroll.dart';
import '../../core/i18n.dart';
import '../../core/shown.dart';
import '../../core/error_text.dart';
import '../../design/tokens.dart';
import '../../design/touches.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/stats.dart';

class StatsPage extends StatefulWidget {
  const StatsPage({super.key});

  @override
  State<StatsPage> createState() => _StatsPageState();
}

class _StatsPageState extends State<StatsPage> with ShownAware {
  WatchStats? _stats;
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
      _loading = true;
      _error = null;
    });
    try {
      final snapshot = await stats().timeout(const Duration(seconds: 10));
      if (!mounted) return;
      setState(() {
        _stats = snapshot;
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
    final snapshot = _stats;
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
                    title: tr('Statistiques'),
                    subtitle: tr('Ce que tu as regardé'),
                    trailing: IconButton(
                      tooltip: tr('Actualiser'),
                      onPressed: _loading ? null : _load,
                      icon: const Icon(Icons.refresh_rounded),
                    ),
                  ),
                  if (_loading && snapshot == null)
                    const GhostLines(poster: false)
                  else if (_error != null)
                    EmptyState(
                      icon: Icons.cloud_off_rounded,
                      title: tr('Statistiques indisponibles'),
                      message: _error!,
                      action: FilledButton.icon(
                        onPressed: _load,
                        icon: const Icon(Icons.refresh_rounded, size: 18),
                        label: Text(tr('Réessayer')),
                      ),
                    )
                  else if (snapshot == null || snapshot.total == 0)
                    EmptyState(
                      icon: Icons.insights_rounded,
                      title: tr('Aucune statistique pour le moment'),
                      message: tr(
                        'Regarde un film ou un épisode : tes chiffres apparaîtront ici.',
                      ),
                    )
                  else ...[
                    _StatGrid(stats: snapshot),
                    if (statsPhrase(snapshot) case final phrase
                        when phrase.isNotEmpty) ...[
                      const SizedBox(height: 16),
                      Row(
                        children: [
                          Icon(
                            Icons.auto_awesome_rounded,
                            size: 18,
                            color: Look.accent,
                          ),
                          const SizedBox(width: 10),
                          Expanded(
                            child: Text(
                              phrase,
                              style: Theme.of(context).textTheme.bodyMedium,
                            ),
                          ),
                        ],
                      ),
                    ],
                    const SizedBox(height: 28),
                    _BreakdownGrid(stats: snapshot),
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

class _StatGrid extends StatelessWidget {
  const _StatGrid({required this.stats});

  final WatchStats stats;

  @override
  Widget build(BuildContext context) {
    final items = [
      _StatData(
        label: tr('Temps passé'),
        text: hoursLabel(stats.minutes),
        value: stats.minutes,
        icon: Icons.schedule_rounded,
        color: Look.accent,
      ),
      _StatData(
        label: tr('Total'),
        value: stats.total,
        icon: Icons.play_circle_fill_rounded,
        color: Look.accent,
      ),
      _StatData(
        label: tr('Aujourd’hui'),
        value: stats.today,
        icon: Icons.today_rounded,
        color: AppColors.info,
      ),
      _StatData(
        label: tr('Cette semaine'),
        value: stats.thisWeek,
        icon: Icons.calendar_view_week_rounded,
        color: AppColors.success,
      ),
      _StatData(
        label: tr('Ce mois'),
        value: stats.thisMonth,
        icon: Icons.calendar_month_rounded,
        color: AppColors.warning,
      ),
      _StatData(
        label: tr('Jours d’affilée'),
        value: stats.streak,
        icon: Icons.local_fire_department_rounded,
        color: AppColors.error,
      ),
    ];
    return LayoutBuilder(
      builder: (context, constraints) {
        final columns = constraints.maxWidth >= 930
            ? 6
            : constraints.maxWidth >= 610
            ? 3
            : 2;
        const spacing = 12.0;
        final width =
            (constraints.maxWidth - spacing * (columns - 1)) / columns;
        return Wrap(
          spacing: spacing,
          runSpacing: spacing,
          children: [
            for (final item in items)
              SizedBox(
                width: width,
                child: _StatCard(data: item),
              ),
          ],
        );
      },
    );
  }
}

/// "45 min", "12 h 30".
String hoursLabel(int minutes) => minutes < 60
    ? '$minutes min'
    : '${minutes ~/ 60} h ${'${minutes % 60}'.padLeft(2, '0')}';

/// What the numbers mean: the days they make, and the row of days to keep.
@visibleForTesting
String statsPhrase(WatchStats stats) {
  final days = stats.minutes ~/ (24 * 60);
  final hours = stats.minutes ~/ 60 % 24;
  final long = days == 0
      ? ''
      : hours == 0
      ? trCount(
          days,
          'C’est l’équivalent de {0} jour entier.',
          'C’est l’équivalent de {0} jours entiers.',
        )
      : trCount(
          days,
          'C’est l’équivalent de {0} jour et {1} h.',
          'C’est l’équivalent de {0} jours et {1} h.',
          [hours],
        );
  final row = stats.streak < 2
      ? ''
      : stats.today == 0
      ? tr(
          'Regarde quelque chose aujourd’hui pour garder tes {0} jours d’affilée.',
          [stats.streak],
        )
      : tr('{0} jours d’affilée, continue comme ça.', [stats.streak]);
  return [long, row].where((part) => part.isNotEmpty).join(' ');
}

class _StatData {
  const _StatData({
    required this.label,
    required this.value,
    required this.icon,
    required this.color,
    this.text,
  });

  final String label;
  final int value;

  /// Instead of the number.
  final String? text;
  final IconData icon;
  final Color color;
}

class _StatCard extends StatelessWidget {
  const _StatCard({required this.data});

  final _StatData data;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Semantics(
      label: '${data.label}: ${data.text ?? data.value}',
      child: Container(
        padding: const EdgeInsets.all(18),
        decoration: BoxDecoration(
          color: Look.surface,
          borderRadius: BorderRadius.circular(18),
          border: Border.all(color: AppColors.borderSoft),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Icon(data.icon, color: data.color, size: 20),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    data.label,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: textTheme.labelMedium,
                  ),
                ),
              ],
            ),
            const SizedBox(height: 14),
            FittedBox(
              fit: BoxFit.scaleDown,
              alignment: Alignment.centerLeft,
              child: Text(
                data.text ?? '${data.value}',
                maxLines: 1,
                style: textTheme.headlineMedium?.copyWith(
                  fontFamily: 'Inter',
                  fontWeight: FontWeight.w700,
                  color: AppColors.text,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _BreakdownGrid extends StatelessWidget {
  const _BreakdownGrid({required this.stats});

  final WatchStats stats;

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final wide = constraints.maxWidth >= 760;
        final width = wide
            ? (constraints.maxWidth - 16) / 2
            : constraints.maxWidth;
        return Column(
          children: [
            Wrap(
              spacing: 16,
              runSpacing: 16,
              children: [
                SizedBox(
                  width: width,
                  child: _BreakdownPanel(
                    whole: stats.total,
                    title: tr('Par fournisseur'),
                    icon: Icons.movie_filter_rounded,
                    entries: stats.byProvider,
                    emptyMessage: tr('Aucune source enregistrée.'),
                  ),
                ),
                SizedBox(
                  width: width,
                  child: _BreakdownPanel(
                    whole: stats.total,
                    title: tr('Genres favoris'),
                    icon: Icons.local_offer_rounded,
                    entries: stats.byGenre,
                    emptyMessage: tr('Aucun genre enregistré.'),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 16),
            _BreakdownPanel(
              whole: stats.total,
              title: tr('Séries les plus regardées'),
              icon: Icons.tv_rounded,
              entries: stats.topSeries,
              emptyMessage: tr('Aucune série enregistrée.'),
            ),
          ],
        );
      },
    );
  }
}

class _BreakdownPanel extends StatelessWidget {
  const _BreakdownPanel({
    required this.whole,
    required this.title,
    required this.icon,
    required this.entries,
    required this.emptyMessage,
  });

  /// Everything watched, of which each line is a part.
  final int whole;
  final String title;
  final IconData icon;
  final List<StatEntry> entries;
  final String emptyMessage;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final visible = entries.take(5).toList();
    final maxCount = visible.fold<int>(
      0,
      (current, entry) => entry.count > current ? entry.count : current,
    );
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(20),
      decoration: BoxDecoration(
        color: Look.surface,
        borderRadius: BorderRadius.circular(20),
        border: Border.all(color: AppColors.borderSoft),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Container(
                width: 38,
                height: 38,
                decoration: BoxDecoration(
                  color: Look.surfaceAlt,
                  borderRadius: BorderRadius.circular(12),
                  border: Border.all(color: AppColors.borderSoft),
                ),
                child: Icon(icon, color: Look.accent, size: 19),
              ),
              const SizedBox(width: 12),
              Expanded(child: Text(title, style: textTheme.titleMedium)),
            ],
          ),
          const SizedBox(height: 16),
          if (visible.isEmpty)
            Text(
              emptyMessage,
              style: textTheme.bodyMedium?.copyWith(color: AppColors.muted),
            )
          else
            for (var index = 0; index < visible.length; index++) ...[
              _BreakdownRow(
                entry: visible[index],
                maxCount: maxCount,
                whole: whole,
                rank: index + 1,
              ),
              if (index < visible.length - 1) const SizedBox(height: 12),
            ],
        ],
      ),
    );
  }
}

class _BreakdownRow extends StatelessWidget {
  const _BreakdownRow({
    required this.entry,
    required this.maxCount,
    required this.whole,
    required this.rank,
  });

  /// Gold, silver and bronze.
  static const _medals = [
    Color(0xFFE6B45E),
    Color(0xFFC3C7D1),
    Color(0xFFC98A5B),
  ];

  final StatEntry entry;
  final int maxCount;
  final int whole;
  final int rank;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final fraction = maxCount <= 0 ? 0.0 : entry.count / maxCount;
    final share = whole <= 0 ? 0 : (entry.count / whole * 100).round();
    final medal = rank <= _medals.length;
    return Semantics(
      label: '$rank. ${entry.label}: ${entry.count}',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Container(
                width: 22,
                height: 22,
                margin: const EdgeInsets.only(right: 10),
                alignment: Alignment.center,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  color: medal ? _medals[rank - 1] : null,
                ),
                child: Text(
                  '$rank',
                  textScaler: TextScaler.noScaling,
                  style: textTheme.labelMedium?.copyWith(
                    height: 1,
                    color: medal ? AppColors.bg : AppColors.muted,
                    fontWeight: FontWeight.w800,
                  ),
                ),
              ),
              Expanded(
                child: Text(
                  entry.label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: textTheme.bodyLarge,
                ),
              ),
              const SizedBox(width: 12),
              Text(
                '${entry.count}',
                style: textTheme.titleSmall?.copyWith(color: Look.accent),
              ),
              if (share > 0 && share <= 100)
                SizedBox(
                  width: MediaQuery.textScalerOf(context).scale(46),
                  child: Text(
                    '$share %',
                    maxLines: 1,
                    textAlign: TextAlign.end,
                    style: textTheme.labelMedium,
                  ),
                ),
            ],
          ),
          const SizedBox(height: 7),
          TweenAnimationBuilder(
            tween: Tween(begin: 0.0, end: fraction.clamp(0.0, 1.0)),
            duration: MediaQuery.disableAnimationsOf(context)
                ? Duration.zero
                : const Duration(milliseconds: 750),
            curve: Curves.easeOutCubic,
            builder: (context, value, _) => LinearProgressIndicator(
              value: value,
              minHeight: 5,
              borderRadius: BorderRadius.circular(3),
              color: Look.accent,
              backgroundColor: Look.surfaceAlt,
            ),
          ),
        ],
      ),
    );
  }
}
