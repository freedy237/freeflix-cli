import 'dart:async';

import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../design/smooth_scroll.dart';
import '../../core/broadcasters.dart';
import '../../core/error_text.dart';
import '../../core/i18n.dart';
import '../../core/shown.dart';
import '../../design/poster.dart';
import '../../core/reminders.dart';
import '../../core/schedule.dart';
import '../../design/rail.dart';
import '../../design/team_badge.dart';
import '../../design/live_score.dart';
import '../../design/tokens.dart';
import '../../src/rust/api/media.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/schedule.dart';
import '../live_tv/live_tabs.dart';
import 'match_reminder.dart';

/// One list of the page: shown at once from the disk, then refreshed.
class _Feed<T> {
  _Feed(
    this.load,
    this.lifetime, {
    this.keepFor,
    this.unfinished,
    this.ongoing,
  });

  /// Whether the list is still being completed: it is asked again soon.
  final bool Function(List<T> items)? unfinished;

  /// Whether something in the list moves by itself, such as a match on air:
  /// it is then asked again as long as it moves.
  final bool Function(List<T> items)? ongoing;
  int _soon = 0;

  final Future<List<T>> Function(bool cached) load;
  final Duration lifetime;

  /// How long a list outlives a service that stopped answering, null for ever.
  /// With a limit, the list of a previous session is only shown until the
  /// service answers.
  final Duration? keepFor;

  List<T> items = const [];
  Object? error;
  bool loading = false;
  DateTime? updated;

  bool get stale {
    final last = updated;
    if (last == null) return true;
    // A match that has just started needs its score, even if the list was
    // quiet a moment before.
    final moving = (ongoing?.call(items) ?? false) || _soon > 0;
    return DateTime.now().difference(last) >
        (moving ? const Duration(seconds: 15) : lifetime);
  }

  Future<void> refresh(void Function() changed, {bool force = false}) async {
    if (loading || (!force && !stale)) return;
    loading = true;
    changed();
    if (items.isEmpty && (keepFor == null || updated == null)) {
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
      // A few times only: some crests exist nowhere.
      final more = unfinished?.call(items) ?? false;
      final moving = ongoing?.call(items) ?? false;
      if (moving) {
        _soon = 8;
      } else if (!more) {
        _soon = 0;
      } else if (_soon == 0) {
        _soon = 8;
      } else if (_soon > 1) {
        _soon -= 1;
      } else {
        _soon = 0;
      }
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
  (cached) async {
    final found = await sportMatches(cached: cached);
    if (!cached) return found;
    // From the last visit: what is over by now says nothing.
    final now = DateTime.now();
    return [
      for (final match in found)
        if (matchState(match, now) != MatchState.ended) match,
    ];
  },
  const Duration(minutes: 2),
  // The service takes matches back: an old list would announce ghosts.
  keepFor: const Duration(minutes: 30),
  // The crests come after the programme.
  unfinished: (matches) => matches.any(
    (match) =>
        match.source == guideSource &&
        match.homeLogo.isEmpty &&
        sportOf(match) == 'Football',
  ),
  // A score moves during the ninety minutes: the list follows it.
  ongoing: (matches) => matches.any(
    (match) => matchState(match, DateTime.now()) == MatchState.live,
  ),
);

/// Have the matches ready before their page opens.
Future<void> warmMatches() => _matches.refresh(() {});

class SchedulePage extends StatefulWidget {
  const SchedulePage({super.key, this.matches = false});

  /// The matches of the day, in the live section; otherwise the anime of the
  /// week.
  final bool matches;

  @override
  State<SchedulePage> createState() => _SchedulePageState();
}

class _SchedulePageState extends State<SchedulePage> with ShownAware {
  bool get _showMatches => widget.matches;
  int? _day;
  String _language = '';
  String _sport = '';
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
  void dispose() {
    _clock?.cancel();
    super.dispose();
  }

  void _changed() {
    if (mounted) setState(() {});
  }

  Future<void> _refresh({bool force = false}) async {
    if (!_showMatches) return _animes.refresh(_changed, force: force);
    await _matches.refresh(_changed, force: force);
    await followMatches(_matches.items);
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
        child: SmoothScroll(
          builder: (context, controller) => CustomScrollView(
            controller: controller,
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
      ),
    );
  }

  Widget _buildHeader(_Feed<Object?> feed) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      if (_showMatches)
        LiveHeader(
          matches: true,
          busy: feed.loading,
          onRefresh: () => unawaited(_refresh(force: true)),
        )
      else
        PageHeader(
          title: tr('Programme'),
          subtitle: tr('Les sorties de la semaine'),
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
      onPressed: () => context.go('/live'),
      icon: const Icon(Icons.live_tv_rounded),
      label: Text(tr('Voir les chaînes')),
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
          label: Text(tr(name.isEmpty ? 'Tous' : name)),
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
    final present = {for (final match in shown) sportOf(match)};
    final names = [
      for (final sport in sports)
        if (present.contains(sport)) sport,
    ];
    final sport = names.contains(_sport) ? _sport : '';
    // Inside a sport, the championships that are announced.
    final counts = <String, int>{};
    for (final match in shown) {
      if (match.championship.isNotEmpty &&
          sportOf(match) == (sport.isEmpty ? names.first : sport)) {
        counts.update(match.championship, (n) => n + 1, ifAbsent: () => 1);
      }
    }
    final championships = sport.isEmpty && names.length > 1
        ? const <String>[]
        : (counts.keys.toList()
            ..sort((a, b) => counts[b]!.compareTo(counts[a]!)));
    final championship = championships.contains(_championship)
        ? _championship
        : '';
    final groups = sport.isEmpty && names.length > 1
        ? groupBySport(shown, now)
        : groupMatches([
            for (final match in shown)
              if ((sport.isEmpty || sportOf(match) == sport) &&
                  (championship.isEmpty || match.championship == championship))
                match,
          ], now);
    return [
      if (names.length > 1)
        SliverToBoxAdapter(
          child: Padding(
            padding: const EdgeInsets.only(bottom: 18),
            child: _buildFilter(
              names,
              sport,
              (name) => setState(() {
                _sport = name;
                _championship = '';
              }),
            ),
          ),
        ),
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

  void _openMatch(SportMatch match) => context.push(matchPage(match));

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
                    : PosterImage(image: release.image, decodeWidth: 246),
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
                        ReminderBell(
                          Reminder(
                            title: release.title,
                            text: tr('{0} : sortie prévue maintenant.', [
                              trName(release.episode),
                            ]),
                            at: release.time,
                            page: '/schedule',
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

extension on DateTime {
  int get unix => millisecondsSinceEpoch ~/ 1000;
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
    final now = DateTime.now();
    final score = liveScore(match, now);
    final channels = match.channels.join(' · ');
    final reminder = matchReminder(
      home: match.home,
      away: match.away,
      channels: channels,
      start: match.start,
      page: matchPage(match),
      now: now,
    );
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
                    [
                      tr(sportOf(match)),
                      if (match.championship.isNotEmpty) match.championship,
                    ].join(' · '),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: textTheme.labelMedium,
                  ),
                ),
                if (live)
                  _Tag(tr('EN DIRECT'), AppColors.error)
                else if (state == MatchState.ended)
                  _Tag(tr('Match terminé'), AppColors.muted)
                else if (reminder != null)
                  ReminderBell(reminder),
              ],
            ),
            Expanded(
              child: Row(
                children: [
                  Expanded(child: _Team(match.home, match.homeLogo)),
                  Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 8),
                    child: live
                        ? (score == null
                              ? const Icon(
                                  Icons.play_circle_fill_rounded,
                                  size: 40,
                                  color: AppColors.accent,
                                )
                              : SizedBox(
                                  width: 96,
                                  height: 40,
                                  child: FittedBox(
                                    fit: BoxFit.scaleDown,
                                    child: LiveScore(
                                      home: score.$1,
                                      away: score.$2,
                                      size: 28,
                                    ),
                                  ),
                                ))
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
            // How far the match is.
            if (live) ...[
              LinearProgressIndicator(
                value: ((now.unix - match.start) / (match.end - match.start))
                    .clamp(0.0, 1.0),
                minHeight: 3,
                color: AppColors.error,
                backgroundColor: AppColors.surfaceAlt,
                borderRadius: BorderRadius.circular(2),
              ),
              const SizedBox(height: 6),
            ],
            Row(
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                Icon(
                  Icons.live_tv_rounded,
                  size: 14,
                  color: channels.isEmpty ? AppColors.muted : AppColors.accent,
                ),
                const SizedBox(width: 6),
                Flexible(
                  child: Text(
                    channels.isEmpty ? tr('Chaîne à confirmer') : channels,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: textTheme.labelMedium,
                  ),
                ),
              ],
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
    return Column(
      mainAxisAlignment: MainAxisAlignment.center,
      children: [
        TeamBadge(name: name, logo: logo, size: 40),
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
