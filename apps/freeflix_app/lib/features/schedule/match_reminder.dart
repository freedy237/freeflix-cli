import 'package:material_ui/material_ui.dart';

import '../../core/i18n.dart';
import '../../core/reminders.dart';
import '../../core/schedule.dart';
import '../../design/tokens.dart';
import '../../src/rust/api/schedule.dart';

/// Told ten minutes before a match: time to settle down.
const _early = 600;

/// The page of a match, with all that is known of it: the teams show at once,
/// and it opens the channels that broadcast it.
String matchPage(SportMatch match) => Uri(
  path: '/detail',
  queryParameters: {
    'source': match.source.isEmpty ? 'Live TV' : match.source,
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
  },
).toString();

/// What to tell about a match, and when; null once it has started. Ten minutes
/// early, or at the kick-off when it is closer than that. Touching the
/// notification of a phone opens [page].
Reminder? matchReminder({
  required String home,
  required String away,
  required String channels,
  required int start,
  required String page,
  required DateTime now,
}) {
  final seconds = now.millisecondsSinceEpoch ~/ 1000;
  if (seconds >= start) return null;
  final early = start - _early > seconds;
  final when = early
      ? tr('Le direct commence à {0}.', [hourLabel(matchTime(start))])
      : tr('Le direct commence.');
  return Reminder(
    title: [home, away].where((name) => name.isNotEmpty).join(' - '),
    text: channels.isEmpty ? when : '$when ${tr('Sur {0}.', [channels])}',
    at: early ? start - _early : start,
    page: page,
  );
}

/// Moves the reminders of the matches whose hour has changed.
Future<void> followMatches(List<SportMatch> matches) {
  final now = DateTime.now();
  return reminders.follow({
    for (final match in matches)
      if (matchReminder(
            home: match.home,
            away: match.away,
            channels: match.channels.join(', '),
            start: match.start,
            page: matchPage(match),
            now: now,
          )
          case final reminder?)
        match.url: reminder,
  });
}

/// Asks to be told when it starts.
class ReminderBell extends StatelessWidget {
  const ReminderBell(this.reminder, {super.key, this.wide = false});

  final Reminder reminder;

  /// A button with its words, rather than the bell alone.
  final bool wide;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: reminders,
    builder: (context, _) {
      final on = reminders.has(reminder);
      final color = on ? AppColors.accent : AppColors.muted;
      final icon = on
          ? Icons.notifications_active_rounded
          : Icons.notification_add_outlined;
      if (wide) {
        return OutlinedButton.icon(
          onPressed: () => reminders.toggle(reminder),
          icon: Icon(icon, size: 20, color: color),
          label: Text(on ? tr('Tu seras prévenu') : tr('Me prévenir')),
          style: OutlinedButton.styleFrom(minimumSize: const Size(190, 48)),
        );
      }
      return SizedBox.square(
        dimension: 32,
        child: IconButton(
          padding: EdgeInsets.zero,
          iconSize: 20,
          tooltip: on ? tr('Ne plus me prévenir') : tr('Me prévenir'),
          isSelected: on,
          color: color,
          onPressed: () => reminders.toggle(reminder),
          icon: Icon(icon),
        ),
      );
    },
  );
}
