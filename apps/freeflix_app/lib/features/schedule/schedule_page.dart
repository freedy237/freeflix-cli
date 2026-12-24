import 'dart:async';

import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../core/error_text.dart';
import '../../core/i18n.dart';
import '../../core/shown.dart';
import '../../core/poster_provider.dart';
import '../../core/reminders.dart';
import '../../core/schedule.dart';
import '../../design/rail.dart';
import '../../design/tokens.dart';
import '../../src/rust/api/media.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/schedule.dart';

/// One list of the page: shown at once from the disk, then refreshed.
class _Feed<T> {
  _Feed(this.load, this.lifetime, {this.keepFor});

  final Future<List<T>> Function(bool cached) load;
  final Duration lifetime;

  /// How long a list outlives a service that stopped answering, null for ever.
  /// With a limit, the list of a previous session is not shown either.
  final Duration? keepFor;

  List<T> items = const [];
  Object? error;
  bool loading = false;
  DateTime? updated;

  bool get stale =>
      updated == null || DateTime.now().difference(updated!) > lifetime;

  Future<void> refresh(void Function() changed, {bool force = false}) async {
    if (loading || (!force && !stale)) return;
    loading = true;
    changed();
    if (items.isEmpty && keepFor == null) {
      try {
        items = await load(true);
        changed();
      } catch (_) {
        // Nothing kept yet.
      }
    }
    try {
      items = await load(false);
      updated = DateTime.now();
      error = null;
    } catch (failure) {
      error = failure;
      final limit = keepFor;
      if (limit != null &&
          (_isEmptyAnswer(failure) ||
              updated == null ||
              DateTime.now().difference(updated!) > limit)) {
        items = const [];
      }
    }
    loading = false;
    changed();
  }
}

/// The service answered, and announces nothing.
bool _isEmptyAnswer(Object? error) =>
    '${error ?? ''}'.contains('le programme reçu est vide');

// Kept between two visits of the page.
final _animes = _Feed<AnimeRelease>(
  (cached) => animeSchedule(cached: cached),
  const Duration(minutes: 10),
);
final _matches = _Feed<SportMatch>(
  (cached) => sportMatches(cached: cached),
  const Duration(minutes: 5),
  // The service takes matches back: an old list would announce ghosts.
  keepFor: const Duration(minutes: 30),
);

class SchedulePage extends StatefulWidget {
  const SchedulePage({super.key, this.showMatches = false});

  final bool showMatches;

  @override
  State<SchedulePage> createState() => _SchedulePageState();
}

class _SchedulePageState extends State<SchedulePage> with ShownAware {
  late bool _showMatches = widget.showMatches;
  int? _day;
  String _language = '';
  String _championship = '';
  Timer? _clock;

  @override
  void onShown() {
    _changed();
    unawaited(_refresh());
  }

  @override
  void initState() {
    super.initState();
    unawaited(_refresh());
    // Statuses follow the clock, and the lists ask for news by themselves.
    _clock = Timer.periodic(const Duration(seconds: 30), (_) {
      if (!shown) return;
      _changed();
      unawaited(_refresh());
    });
  }

  @override
  void didUpdateWidget(SchedulePage old) {
    super.didUpdateWidget(old);
    if (old.showMatches != widget.showMatches) _select(widget.showMatches);
  }

  @override
  void dispose() {
    _clock?.cancel();
    super.dispose();
  }

  void _changed() {
    if (mounted) setState(() {});
  }

  Future<void> _refresh({bool force = false}) => _showMatches
      ? _matches.refresh(_changed, force: force)
      : _animes.refresh(_changed, force: force);

  void _select(bool matches) {
    setState(() => _showMatches = matches);
    unawaited(_refresh());
  }

  @override
  Widget build(BuildContext context) {
    final feed = _showMatches ? _matches : _animes;
    final padding = pagePadding(context);
    return SafeArea(
      child: RefreshIndicator(
        color: AppColors.accent,
        backgroundColor: AppColors.surface,
        onRefresh: () => _refresh(force: true),
        child: CustomScrollView(
          physics: const AlwaysScrollableScrollPhysics(),
          slivers: [
            SliverPadding(
              padding: padding.copyWith(bottom: 0),
              sliver: SliverToBoxAdapter(child: _buildHeader(feed)),
            ),
            SliverPadding(
              padding: padding.copyWith(top: 0),
              sliver: SliverMainAxisGroup(
                slivers: _showMatches ? _buildMatches() : _buildAnimes(),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildHeader(_Feed<Object?> feed) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      PageHeader(
        title: tr('Programme'),
        subtitle: _showMatches
            ? tr('Le sport en direct')
            : tr('Les sorties de la semaine'),
        trailing: feed.loading
            ? const Padding(
                padding: EdgeInsets.all(14),
                child: SizedBox.square(
                  dimension: 20,
                  child: CircularProgressIndicator(strokeWidth: 2),
                ),
              )
            : IconButton(
                tooltip: tr('Actualiser'),
                onPressed: () => unawaited(_refresh(force: true)),
                icon: const Icon(Icons.refresh_rounded),
              ),
      ),
      SegmentedButton<bool>(
        showSelectedIcon: false,
        style: SegmentedButton.styleFrom(
          selectedBackgroundColor: AppColors.accentSoft,
          selectedForegroundColor: AppColors.text,
        ),
        segments: [
          ButtonSegment(
            value: false,
            icon: const Icon(Icons.calendar_month_rounded),
            label: Text(tr('Animes')),
          ),
          ButtonSegment(
            value: true,
            icon: const Icon(Icons.sports_soccer_rounded),
            label: Text(tr('Matchs')),
          ),
        ],
        selected: {_showMatches},
        onSelectionChanged: (selection) => _select(selection.first),
      ),
      const SizedBox(height: 18),
      if (feed.error != null && feed.items.isNotEmpty)
        Padding(
          padding: const EdgeInsets.only(bottom: 14),
          child: Text(
            tr('Pas de connexion : dernier programme connu.'),
            style: const TextStyle(color: AppColors.warning),
          ),
        ),
    ],
  );

  /// Waiting, failed or empty; null when there is something to show.
  Widget? _buildState(_Feed<Object?> feed, String empty) {
    if (feed.items.isNotEmpty) return null;
    // Only an answer without any match means that there is none. A service
    // that cannot be reached must not pass for a day without football.
    if (_showMatches && _isEmptyAnswer(feed.error)) return _noMatch();
    if (_showMatches && feed.error != null) {
      return EmptyState(
        icon: Icons.cloud_off_rounded,
        title: tr('Service des matchs injoignable'),
        message: tr(
          'Il y a peut-être des matchs aujourd’hui, mais leur source ne répond plus.',
        ),
        action: FilledButton.icon(
          onPressed: () => unawaited(_refresh(force: true)),
          icon: const Icon(Icons.refresh_rounded),
          label: Text(tr('Réessayer')),
        ),
      );
    }
    if (feed.error != null) {
      return EmptyState(
        icon: Icons.cloud_off_rounded,
        title: tr('Programme indisponible'),
        message: errorText(feed.error!),
        action: FilledButton.icon(
          onPressed: () => unawaited(_refresh(force: true)),
          icon: const Icon(Icons.refresh_rounded),
          label: Text(tr('Réessayer')),
        ),
      );
    }
    if (feed.updated == null) {
      return const Padding(
        padding: EdgeInsets.all(60),
        child: Center(child: CircularProgressIndicator()),
      );
    }
    return EmptyState(
      icon: Icons.event_busy_rounded,
      title: empty,
      message: tr('Reviens un peu plus tard.'),
    );
  }

  Widget _noMatch() => EmptyState(
    icon: Icons.sports_soccer_rounded,
    title: tr('Aucun match aujourd’hui'),
    message: tr(
      'Rien n’est annoncé pour l’instant. Les matchs s’afficheront ici dès leur publication.',
    ),
    action: OutlinedButton.icon(
      onPressed: () => _select(false),
      icon: const Icon(Icons.calendar_month_rounded),
      label: Text(tr('Voir les animes de la semaine')),
    ),
  );

  Widget _buildFilter(
    List<String> names,
    String selected,
    ValueChanged<String> onSelected,
  ) => SizedBox(
    height: 44,
    child: ListView.separated(
      scrollDirection: Axis.horizontal,
      itemCount: names.length + 1,
      separatorBuilder: (context, index) => const SizedBox(width: 8),
      itemBuilder: (context, index) {
        final name = index == 0 ? '' : names[index - 1];
        return ChoiceChip(
          label: Text(name.isEmpty ? tr('Tous') : name),
          selected: selected == name,
          showCheckmark: false,
          onSelected: (_) => onSelected(name),
        );
      },
    ),
  );

  List<Widget> _buildAnimes() {
    final state = _buildState(_animes, tr('Aucune sortie annoncée'));
    if (state != null) return [SliverToBoxAdapter(child: state)];
    final english = contentLanguage.value == 'en';
    final all = releasesFor(contentLanguage.value, _animes.items);
    final languages = {
      for (final release in all)
        if (!english && release.language.isNotEmpty) release.language,
    }.toList()..sort();
    final language = languages.contains(_language) ? _language : '';
    // Every day stays, even when the filter empties it.
    final days = groupReleases(all);
    final today = todayIndex([
      for (final (_, date, _) in days) date,
    ], DateTime.now());
    final selected = (_day ?? today).clamp(0, days.length - 1);
    final releases = [
      for (final release in days[selected].$3)
        if (language.isEmpty || release.language == language) release,
    ];
    return [
      SliverToBoxAdapter(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            _DayBar(
              days: [for (final (day, date, _) in days) (day, date)],
              today: today,
              selected: selected,
              onSelected: (day) => setState(() => _day = day),
            ),
            const SizedBox(height: 12),
            if (languages.length > 1) ...[
              _buildFilter(
                languages,
                language,
                (name) => setState(() => _language = name),
              ),
              const SizedBox(height: 16),
            ],
            if (releases.isEmpty)
              EmptyState(
                icon: Icons.event_busy_rounded,
                title: tr('Rien ce jour-là'),
                message: tr('Choisis un autre jour ou une autre langue.'),
              ),
          ],
        ),
      ),
      SliverGrid.builder(
        gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
          maxCrossAxisExtent: 460,
          mainAxisExtent: 116,
          mainAxisSpacing: 12,
          crossAxisSpacing: 12,
        ),
        itemCount: releases.length,
        itemBuilder: (context, index) => _ReleaseCard(
          release: releases[index],
          onTap: () => _openRelease(releases[index]),
        ),
      ),
    ];
  }

  List<Widget> _buildMatches() {
    final now = DateTime.now();
    final state = _buildState(_matches, tr('Aucun match annoncé'));
    if (state != null) return [SliverToBoxAdapter(child: state)];
    final shown = _matches.items;
    if (shown.isEmpty) {
      return [SliverToBoxAdapter(child: _noMatch())];
    }
    final championships = {
      for (final match in shown)
        if (match.championship.isNotEmpty) match.championship,
    }.toList();
    final championship = championships.contains(_championship)
        ? _championship
        : '';
    final groups = groupMatches([
      for (final match in shown)
        if (championship.isEmpty || match.championship == championship) match,
    ], now);
    return [
      if (championships.length > 1)
        SliverToBoxAdapter(
          child: Padding(
            padding: const EdgeInsets.only(bottom: 18),
            child: _buildFilter(
              championships,
              championship,
              (name) => setState(() => _championship = name),
            ),
          ),
        ),
      for (final (title, matches) in groups) ...[
        SliverToBoxAdapter(
          child: SectionHeader(
            title: title,
            subtitle: trCount(matches.length, '{0} match', '{0} matchs'),
          ),
        ),
        SliverPadding(
          padding: const EdgeInsets.only(bottom: 28),
          sliver: SliverGrid.builder(
            gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
              maxCrossAxisExtent: 460,
              mainAxisExtent: 158,
              mainAxisSpacing: 12,
              crossAxisSpacing: 12,
            ),
            itemCount: matches.length,
            itemBuilder: (context, index) => _MatchCard(
              match: matches[index],
              state: matchState(matches[index], now),
              onTap: () => _openMatch(matches[index]),
            ),
          ),
        ),
      ],
    ];
  }

  void _openRelease(AnimeRelease release) => _open({
    'source': 'Anime-Sama',
    'url': release.url,
    'kind': 'anime',
    'title': release.title,
    'image': release.image,
  });

  void _openMatch(SportMatch match) {
    _open({
      'source': 'Live TV',
      'url': match.url,
      'kind': 'live',
      'title': '${match.home} - ${match.away}',
      'image': match.homeLogo,
      'homeLogo': match.homeLogo,
      'awayLogo': match.awayLogo,
      'homeTeam': match.home,
      'awayTeam': match.away,
      'championship': match.championship,
      'channels': match.channels.join(' · '),
      'start': '${match.start}',
      'end': '${match.end}',
    });
  }

  void _open(Map<String, String> query) =>
      context.push(Uri(path: '/detail', queryParameters: query).toString());
}

class _DayBar extends StatelessWidget {
  const _DayBar({
    required this.days,
    required this.today,
    required this.selected,
    required this.onSelected,
  });

  final List<(String, String)> days;
  final int today;
  final int selected;
  final ValueChanged<int> onSelected;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      // The whole week at once, even on a phone.
      final width =
          ((constraints.maxWidth - 6 * (days.length - 1)) / days.length).clamp(
            0.0,
            118.0,
          );
      final short = width < 96;
      return Row(
        children: [
          for (final (index, (day, date)) in days.indexed) ...[
            if (index > 0) const SizedBox(width: 6),
            SizedBox(
              width: width,
              child: _DayButton(
                day: short && day.length > 3
                    ? tr(day).substring(0, 3)
                    : tr(day),
                date: date,
                today: index == today,
                selected: index == selected,
                onTap: () => onSelected(index),
              ),
            ),
          ],
        ],
      );
    },
  );
}

class _DayButton extends StatelessWidget {
  const _DayButton({
    required this.day,
    required this.date,
    required this.today,
    required this.selected,
    required this.onTap,
  });

  final String day;
  final String date;
  final bool today;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => Semantics(
    selected: selected,
    child: Material(
      color: selected ? AppColors.accent : AppColors.surface,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(14),
        side: BorderSide(
          color: today || selected ? AppColors.accent : AppColors.borderSoft,
        ),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 10),
          child: Column(
            children: [
              Text(
                day,
                maxLines: 1,
                style: TextStyle(
                  fontWeight: FontWeight.w700,
                  fontSize: 13,
                  color: selected ? AppColors.bg : AppColors.text,
                ),
              ),
              const SizedBox(height: 2),
              Text(
                date,
                maxLines: 1,
                style: TextStyle(
                  fontSize: 11,
                  color: selected ? AppColors.bg : AppColors.muted,
                ),
              ),
            ],
          ),
        ),
      ),
    ),
  );
}

class _Tag extends StatelessWidget {
  const _Tag(this.label, this.color);

  final String label;
  final Color color;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
    decoration: BoxDecoration(
      color: color.withValues(alpha: 0.18),
      borderRadius: BorderRadius.circular(99),
    ),
    child: Text(
      label,
      maxLines: 1,
      style: TextStyle(fontSize: 11, fontWeight: FontWeight.w700, color: color),
    ),
  );
}

class _CardFrame extends StatelessWidget {
  const _CardFrame({required this.onTap, required this.child, this.border});

  final VoidCallback onTap;
  final Widget child;
  final Color? border;

  @override
  Widget build(BuildContext context) => Material(
    color: AppColors.surface,
    clipBehavior: Clip.antiAlias,
    shape: RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(16),
      side: BorderSide(color: border ?? AppColors.borderSoft),
    ),
    child: InkWell(onTap: onTap, child: child),
  );
}

class _ReleaseCard extends StatelessWidget {
  const _ReleaseCard({required this.release, required this.onTap});

  final AnimeRelease release;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final (status, color) = release.state.isNotEmpty
        ? (tr(release.state), AppColors.error)
        : release.released
        ? (tr('Sorti'), AppColors.success)
        : (tr('À venir'), AppColors.warning);
    return _CardFrame(
      onTap: onTap,
      child: Row(
        children: [
          SizedBox(
            width: 82,
            height: double.infinity,
            child: Stack(
              fit: StackFit.expand,
              children: [
                release.image.isEmpty
                    ? const _NoPicture(Icons.movie_rounded)
                    : Image(
                        image: ResizeImage(
                          PosterProvider(release.image),
                          width: 246,
                        ),
                        fit: BoxFit.cover,
                        errorBuilder: (context, error, stackTrace) =>
                            const _NoPicture(Icons.movie_rounded),
                      ),
                CardRatingBadge(
                  card: MediaCard(
                    source: 'Anime-Sama',
                    title: release.title,
                    url: release.url,
                    image: release.image,
                    kind: 'anime',
                    subtitle: '',
                  ),
                ),
              ],
            ),
          ),
          Expanded(
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisAlignment: MainAxisAlignment.center,
                children: [
                  Text(
                    release.title,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: textTheme.titleSmall,
                  ),
                  if (release.episode.isNotEmpty)
                    Text(
                      trName(release.episode),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: textTheme.labelMedium,
                    ),
                  const SizedBox(height: 8),
                  Row(
                    children: [
                      Text(
                        release.time == 0
                            ? '--:--'
                            : hourLabel(unixTime(release.time)),
                        style: const TextStyle(
                          fontWeight: FontWeight.w700,
                          color: AppColors.accent,
                        ),
                      ),
                      const SizedBox(width: 10),
                      if (release.time > DateTime.now().unix &&
                          release.state.isEmpty)
                        _Bell(
                          Reminder(
                            title: release.title,
                            text: tr('{0} : sortie prévue maintenant.', [
                              trName(release.episode),
                            ]),
                            at: release.time,
                          ),
                        ),
                      _Tag(status, color),
                      const SizedBox(width: 6),
                      if (release.language.isNotEmpty &&
                          contentLanguage.value != 'en')
                        Flexible(child: _Tag(release.language, AppColors.info)),
                    ],
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// Told ten minutes before a match: time to find a channel.
const _early = 600;

extension on DateTime {
  int get unix => millisecondsSinceEpoch ~/ 1000;
}

/// Asks to be told when it starts.
class _Bell extends StatelessWidget {
  const _Bell(this.reminder);

  final Reminder reminder;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: reminders,
    builder: (context, _) {
      final on = reminders.has(reminder);
      return SizedBox.square(
        dimension: 32,
        child: IconButton(
          padding: EdgeInsets.zero,
          iconSize: 20,
          tooltip: on ? tr('Ne plus me prévenir') : tr('Me prévenir'),
          isSelected: on,
          color: on ? AppColors.accent : AppColors.muted,
          onPressed: () => reminders.toggle(reminder),
          icon: Icon(
            on
                ? Icons.notifications_active_rounded
                : Icons.notification_add_outlined,
          ),
        ),
      );
    },
  );
}

class _NoPicture extends StatelessWidget {
  const _NoPicture(this.icon);

  final IconData icon;

  @override
  Widget build(BuildContext context) => ColoredBox(
    color: AppColors.surfaceAlt,
    child: Center(child: Icon(icon, color: AppColors.border)),
  );
}

class _MatchCard extends StatelessWidget {
  const _MatchCard({
    required this.match,
    required this.state,
    required this.onTap,
  });

  final SportMatch match;
  final MatchState state;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final live = state == MatchState.live;
    final start = matchTime(match.start);
    return _CardFrame(
      onTap: onTap,
      border: live ? AppColors.error.withValues(alpha: 0.6) : null,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(14, 12, 14, 12),
        child: Column(
          children: [
            Row(
              children: [
                Expanded(
                  child: Text(
                    match.championship,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: textTheme.labelMedium,
                  ),
                ),
                if (live)
                  _Tag(tr('EN DIRECT'), AppColors.error)
                else if (state == MatchState.ended)
                  _Tag(tr('Match terminé'), AppColors.muted)
                else if (match.start - _early > DateTime.now().unix)
                  _Bell(
                    Reminder(
                      title: '${match.home} - ${match.away}',
                      text: tr('Le match commence à {0}.', [hourLabel(start)]),
                      at: match.start - _early,
                    ),
                  ),
              ],
            ),
            Expanded(
              child: Row(
                children: [
                  Expanded(child: _Team(match.home, match.homeLogo)),
                  Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 8),
                    child: live
                        ? const Icon(
                            Icons.play_circle_fill_rounded,
                            size: 40,
                            color: AppColors.accent,
                          )
                        : Column(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Text(
                                hourLabel(start),
                                style: textTheme.titleLarge,
                              ),
                              Text(
                                dayLabel(start, cameroonTime(DateTime.now())),
                                style: textTheme.labelMedium,
                              ),
                            ],
                          ),
                  ),
                  Expanded(child: _Team(match.away, match.awayLogo)),
                ],
              ),
            ),
            Text(
              match.channels.join(' · '),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: textTheme.labelMedium,
            ),
          ],
        ),
      ),
    );
  }
}

class _Team extends StatelessWidget {
  const _Team(this.name, this.logo);

  final String name;
  final String logo;

  @override
  Widget build(BuildContext context) {
    const fallback = Icon(
      Icons.shield_rounded,
      size: 38,
      color: AppColors.border,
    );
    return Column(
      mainAxisAlignment: MainAxisAlignment.center,
      children: [
        SizedBox.square(
          dimension: 40,
          child: logo.isEmpty
              ? fallback
              : Image(
                  image: ResizeImage(PosterProvider(logo), width: 120),
                  fit: BoxFit.contain,
                  errorBuilder: (context, error, stackTrace) => fallback,
                ),
        ),
        const SizedBox(height: 6),
        Text(
          name,
          maxLines: 2,
          overflow: TextOverflow.ellipsis,
          textAlign: TextAlign.center,
          style: Theme.of(context).textTheme.titleSmall?.copyWith(fontSize: 13),
        ),
      ],
    );
  }
}
