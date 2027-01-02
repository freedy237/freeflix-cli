import 'package:material_ui/material_ui.dart';

import '../../core/i18n.dart';
import '../../core/schedule.dart';
import '../../design/live_score.dart';
import '../../design/team_badge.dart';
import '../../design/tokens.dart';
import '../../src/rust/api/schedule.dart';

/// A match on the home page: one team on each side, the hour between them, at
/// the same height on every card whatever the length of the names.
class MatchTile extends StatelessWidget {
  const MatchTile({super.key, required this.match});

  final SportMatch match;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final now = DateTime.now();
    final state = matchState(match, now);
    final live = state == MatchState.live;
    final score = liveScore(match, now);
    final color = switch (state) {
      MatchState.live => AppColors.error,
      MatchState.upcoming => AppColors.warning,
      MatchState.ended => AppColors.muted,
    };
    final start = matchTime(match.start);
    return Column(
      children: [
        Row(
          children: [
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
              decoration: BoxDecoration(
                color: color.withValues(alpha: 0.18),
                borderRadius: BorderRadius.circular(99),
              ),
              child: Text(
                switch (state) {
                  MatchState.live => tr('EN DIRECT'),
                  MatchState.upcoming => tr('À VENIR'),
                  MatchState.ended => tr('Match terminé'),
                },
                style: TextStyle(
                  fontFamily: 'Inter',
                  fontSize: 10,
                  fontWeight: FontWeight.w800,
                  letterSpacing: 0.8,
                  color: color,
                ),
              ),
            ),
            const Spacer(),
            Icon(_sportIcon(sportOf(match)), color: AppColors.accent, size: 20),
          ],
        ),
        Expanded(
          child: Center(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(child: _Side(match.home, match.homeLogo)),
                SizedBox(
                  width: 62,
                  height: _Side.crest,
                  child: FittedBox(
                    fit: BoxFit.scaleDown,
                    child: live
                        ? (score == null
                              ? const Icon(
                                  Icons.play_circle_fill_rounded,
                                  size: 34,
                                  color: AppColors.accent,
                                )
                              : LiveScore(
                                  home: score.$1,
                                  away: score.$2,
                                  size: 22,
                                ))
                        : Column(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Text(
                                hourLabel(start),
                                style: textTheme.titleMedium,
                              ),
                              Text(
                                dayLabel(start, cameroonTime(now)),
                                style: textTheme.labelSmall,
                              ),
                            ],
                          ),
                  ),
                ),
                Expanded(child: _Side(match.away, match.awayLogo)),
              ],
            ),
          ),
        ),
        Text(
          [
            if (match.championship.isNotEmpty) match.championship,
            ...match.channels,
          ].join(' · '),
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          textAlign: TextAlign.center,
          style: textTheme.labelMedium,
        ),
      ],
    );
  }
}

IconData _sportIcon(String sport) => switch (sport) {
  'Football' => Icons.sports_soccer_rounded,
  'Basket' => Icons.sports_basketball_rounded,
  'Football américain' => Icons.sports_football_rounded,
  'Hockey' => Icons.sports_hockey_rounded,
  'Handball' => Icons.sports_handball_rounded,
  'Volley' => Icons.sports_volleyball_rounded,
  'Rugby' => Icons.sports_rugby_rounded,
  'Tennis' => Icons.sports_tennis_rounded,
  'Baseball' => Icons.sports_baseball_rounded,
  _ => Icons.emoji_events_rounded,
};

class _Side extends StatelessWidget {
  const _Side(this.name, this.logo);

  static const crest = 46.0;

  final String name;
  final String logo;

  @override
  Widget build(BuildContext context) => Column(
    mainAxisSize: MainAxisSize.min,
    children: [
      TeamBadge(name: name, logo: logo, size: crest),
      const SizedBox(height: 6),
      // Always two lines high: the crests stay in line from card to card.
      SizedBox(
        height: 32,
        child: Text(
          name,
          maxLines: 2,
          overflow: TextOverflow.ellipsis,
          textAlign: TextAlign.center,
          textScaler: TextScaler.noScaling,
          style: Theme.of(context).textTheme.titleSmall
              ?.copyWith(fontSize: 12.5, height: 1.25),
        ),
      ),
    ],
  );
}
