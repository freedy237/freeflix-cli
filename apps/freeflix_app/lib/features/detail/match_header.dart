import 'package:material_ui/material_ui.dart';

import '../../core/i18n.dart';
import '../../core/schedule.dart'
    show cameroonTime, dayLabel, hourLabel, matchTime, unixTime;
import '../../design/ambient.dart';
import '../../design/live_score.dart';
import '../../design/team_badge.dart';
import '../../design/tokens.dart';

/// Everything the schedule already knows about a match, handed to its detail
/// page through the route. Keeps both crests and the broadcast details visible
/// without asking the source again.
class MatchDetails {
  const MatchDetails({
    this.homeTeam = '',
    this.awayTeam = '',
    this.homeLogo = '',
    this.awayLogo = '',
    this.championship = '',
    this.channels = '',
    this.start = 0,
    this.end = 0,
    this.homeScore = -1,
    this.awayScore = -1,
  });

  factory MatchDetails.fromQuery(Map<String, String> query) => MatchDetails(
    homeTeam: query['homeTeam'] ?? '',
    awayTeam: query['awayTeam'] ?? '',
    homeLogo: query['homeLogo'] ?? query['image'] ?? '',
    awayLogo: query['awayLogo'] ?? '',
    championship: query['championship'] ?? '',
    channels: query['channels'] ?? '',
    start: int.tryParse(query['start'] ?? '') ?? 0,
    end: int.tryParse(query['end'] ?? '') ?? 0,
    homeScore: int.tryParse(query['homeScore'] ?? '') ?? -1,
    awayScore: int.tryParse(query['awayScore'] ?? '') ?? -1,
  );

  final String homeTeam;
  final String awayTeam;
  final String homeLogo;
  final String awayLogo;
  final String championship;
  final String channels;
  final int start;
  final int end;
  final int homeScore;
  final int awayScore;

  bool get isEmpty =>
      homeTeam.isEmpty &&
      awayTeam.isEmpty &&
      homeLogo.isEmpty &&
      awayLogo.isEmpty &&
      championship.isEmpty &&
      channels.isEmpty &&
      start == 0 &&
      end == 0;

  bool isUpcoming(DateTime now) => start > 0 && now.isBefore(unixTime(start));

  bool isOver(DateTime now) => end > 0 && !now.isBefore(unixTime(end));

  bool get hasTeams =>
      homeTeam.isNotEmpty ||
      awayTeam.isNotEmpty ||
      homeLogo.isNotEmpty ||
      awayLogo.isNotEmpty;

  /// The score of a match on air, or null when it is not live or not known.
  (int, int)? scoreAt(DateTime now) {
    if (isUpcoming(now) || isOver(now)) return null;
    if (homeScore < 0 || awayScore < 0) return null;
    return (homeScore, awayScore);
  }
}

/// Both teams face to face, the kick-off between them.
class MatchHeader extends StatelessWidget {
  const MatchHeader({
    super.key,
    required this.match,
    this.actions,
    this.busy = false,
  });

  final MatchDetails match;
  final Widget? actions;
  final bool busy;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final quiet = AppColors.text.withValues(alpha: 0.72);
    return LayoutBuilder(
      builder: (context, constraints) {
        final wide = constraints.maxWidth >= 640;
        final crest = wide ? 148.0 : 84.0;
        return Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 940),
            child: Column(
              children: [
                SizedBox(height: wide ? 28 : 8),
                if (match.championship.isNotEmpty)
                  Text(
                    match.championship,
                    textAlign: TextAlign.center,
                    style: textTheme.titleLarge?.copyWith(
                      fontSize: wide ? 20 : 17,
                    ),
                  ),
                if (match.channels.isNotEmpty) ...[
                  const SizedBox(height: 6),
                  Text(
                    match.channels,
                    textAlign: TextAlign.center,
                    style: textTheme.bodyMedium?.copyWith(color: quiet),
                  ),
                ],
                SizedBox(height: wide ? 44 : 28),
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(
                      child: _Side(
                        name: match.homeTeam,
                        logo: match.homeLogo,
                        size: crest,
                        wide: wide,
                      ),
                    ),
                    // As tall as the crests, so that both are on one line.
                    SizedBox(
                      height: crest,
                      width: wide ? 220 : 88,
                      child: Center(
                        child: FittedBox(
                          fit: BoxFit.scaleDown,
                          child: _KickOff(match: match, wide: wide),
                        ),
                      ),
                    ),
                    Expanded(
                      child: _Side(
                        name: match.awayTeam,
                        logo: match.awayLogo,
                        size: crest,
                        wide: wide,
                      ),
                    ),
                  ],
                ),
                SizedBox(height: wide ? 44 : 32),
                ?actions,
                if (busy) ...[
                  if (actions != null) const SizedBox(height: 24),
                  const SizedBox(
                    width: 190,
                    child: LinearProgressIndicator(
                      color: AppColors.accent,
                      backgroundColor: AppColors.surfaceAlt,
                      borderRadius: BorderRadius.all(Radius.circular(2)),
                    ),
                  ),
                ],
                const SizedBox(height: 32),
              ],
            ),
          ),
        );
      },
    );
  }
}

class _KickOff extends StatelessWidget {
  const _KickOff({required this.match, required this.wide});

  final MatchDetails match;
  final bool wide;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final now = DateTime.now();
    final (label, color) = _status(now);
    final score = match.scoreAt(now);
    return Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 5),
          decoration: BoxDecoration(
            color: color.withValues(alpha: 0.18),
            borderRadius: BorderRadius.circular(99),
          ),
          child: Text(
            label,
            style: textTheme.bodyMedium?.copyWith(
              color: color,
              fontSize: 13,
              fontWeight: FontWeight.w700,
            ),
          ),
        ),
        if (score != null) ...[
          const SizedBox(height: 10),
          LiveScore(
            home: score.$1,
            away: score.$2,
            size: wide ? 48 : 32,
          ),
          if (match.start > 0) ...[
            const SizedBox(height: 6),
            Text(
              dayLabel(matchTime(match.start), cameroonTime(now)),
              style: textTheme.bodyMedium?.copyWith(
                color: AppColors.text.withValues(alpha: 0.72),
              ),
            ),
          ],
        ] else if (match.start > 0) ...[
          const SizedBox(height: 10),
          Text(
            hourLabel(matchTime(match.start)),
            style: textTheme.displayMedium?.copyWith(fontSize: wide ? 52 : 34),
          ),
          const SizedBox(height: 4),
          Text(
            dayLabel(matchTime(match.start), cameroonTime(now)),
            style: textTheme.bodyMedium?.copyWith(
              color: AppColors.text.withValues(alpha: 0.72),
            ),
          ),
        ],
      ],
    );
  }

  (String, Color) _status(DateTime now) {
    if (match.isUpcoming(now)) return (tr('À venir'), AppColors.warning);
    if (match.isOver(now)) return (tr('Match terminé'), AppColors.text);
    return (tr('En direct'), AppColors.error);
  }
}

class _Side extends StatelessWidget {
  const _Side({
    required this.name,
    required this.logo,
    required this.size,
    required this.wide,
  });

  final String name;
  final String logo;
  final double size;
  final bool wide;

  @override
  Widget build(BuildContext context) {
    return Column(
      children: [
        TeamBadge(name: name, logo: logo, size: size),
        const SizedBox(height: 18),
        Text(
          name,
          maxLines: 3,
          overflow: TextOverflow.ellipsis,
          textAlign: TextAlign.center,
          style: Theme.of(context).textTheme.headlineSmall?.copyWith(
            fontSize: wide ? 28 : 16,
            letterSpacing: wide ? -0.5 : 0,
          ),
        ),
      ],
    );
  }
}

/// Why there is nothing to play, below the teams.
class MatchNotice extends StatelessWidget {
  const MatchNotice({super.key, required this.match, required this.onRetry});

  final MatchDetails match;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final now = DateTime.now();
    final (title, message) = match.isUpcoming(now)
        ? (
            tr('Ce match n’est pas encore diffusé'),
            tr('Le flux s’ouvre au coup d’envoi.'),
          )
        : match.isOver(now)
        ? (
            tr('La diffusion est terminée'),
            tr('La chaîne a coupé le flux de ce match.'),
          )
        : (tr('Le flux ne répond pas'), tr('Réessaie dans quelques minutes.'));
    return Column(
      children: [
        Text(title, textAlign: TextAlign.center, style: textTheme.titleLarge),
        const SizedBox(height: 8),
        Text(
          message,
          textAlign: TextAlign.center,
          style: textTheme.bodyMedium?.copyWith(
            color: AppColors.text.withValues(alpha: 0.72),
          ),
        ),
        const SizedBox(height: 22),
        FilledButton.icon(
          autofocus: true,
          onPressed: onRetry,
          icon: const Icon(Icons.refresh_rounded, size: 18),
          label: Text(tr('Réessayer')),
        ),
      ],
    );
  }
}

/// Each team lights its own side of the page; the middle stays dark, where the
/// kick-off is read.
class MatchLight extends StatelessWidget {
  const MatchLight({super.key, required this.home, required this.away});

  final String home;
  final String away;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      Expanded(child: _half(home, Alignment.centerLeft)),
      Expanded(child: _half(away, Alignment.centerRight)),
    ],
  );

  Widget _half(String image, Alignment outside) => ShaderMask(
    blendMode: BlendMode.dstIn,
    shaderCallback: LinearGradient(
      begin: outside,
      end: -outside,
      stops: const [0.25, 1],
      colors: const [Colors.white, Colors.transparent],
    ).createShader,
    child: AmbientLight(image: image),
  );
}
